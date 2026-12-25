//! The `docker` provider: runs each session in a fresh container, through the Docker CLI.
//!
//! For each session it:
//! 1. reads the runner file the claim carries, and pulls `platform.linux.dockerImage` (with the
//!    registry credential named by `registryCredentialSecretName`, read from this runner's own
//!    environment as `user:password`), then records the image digest as the session's placement;
//! 2. starts a container with `instanceShape` as `--cpus` and `--memory`, the workspace mounted
//!    at `/workspace`, and a tmpfs at `/forge/secrets` for the secrets. Its network is `none`
//!    when the policy denies all egress, else the internal network behind the egress proxy;
//! 3. runs `setupCommands` as one `bash -e` script, as root;
//! 4. runs `argv` as this runner's user, with the prompt on stdin;
//! 5. removes the container. A new session gets a new container.
//!
//! The container never gets the runner token, and has no route to the Forge API: the internal
//! network has no route out, the proxy refuses the API's host and addresses, and the runner
//! refuses to start when the API answers on the network's gateway (a server listening on every
//! address of this machine).
//!
//! The gateway is this machine, so any other service listening on every address answers there
//! too, and so do the other containers on the network. Before anything runs in an egress
//! container, a short-lived helper that shares its network namespace, with `NET_ADMIN` (which the
//! session's own container never has), loads rules that let it reach only loopback and the
//! proxy's port on the gateway. A container whose rules fail to load is removed and the attempt
//! fails.

use crate::client::types;
use crate::proxy::{Egress, Platform, Proxy};
use crate::runner::{
    Ctx, Lease, Log, Outcome, RunnerArgs, exited, kind, model, run_logged, runner_name, until_lost, working_directory,
};
use anyhow::{Context, bail};
use serde_json::{Map, Value, json};
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::Stdio;

pub const WORKSPACE: &str = "/workspace";
pub const SECRETS: &str = "/forge/secrets";

fn container_directory(relative: Option<&str>) -> String {
    relative.map_or_else(|| WORKSPACE.into(), |path| format!("{WORKSPACE}/{path}"))
}

pub struct Docker {
    cli: String,
    pull_always: bool,
    network: String,
    proxy: Proxy,
    gateway: IpAddr,
    /// The image that loads each egress container's rules; `None` when turned off.
    firewall: Option<String>,
}

/// The image built for the fence when `--docker-firewall-image` names none.
pub const FIREWALL_IMAGE: &str = "forge-egress-firewall:1";
const FIREWALL_DOCKERFILE: &str = "FROM alpine:3.20\nRUN apk add --no-cache iptables ip6tables\n";

/// The IPv4 rules for an egress container: loopback (Docker's DNS), and the proxy.
pub fn fence_v4(gateway: IpAddr, proxy_port: u16) -> String {
    format!(
        "*filter\n:INPUT ACCEPT [0:0]\n:FORWARD DROP [0:0]\n:OUTPUT DROP [0:0]\n\
         -A OUTPUT -o lo -j ACCEPT\n\
         -A OUTPUT -d {gateway}/32 -p tcp --dport {proxy_port} -j ACCEPT\n\
         -A OUTPUT -p tcp -j REJECT --reject-with tcp-reset\n\
         -A OUTPUT -j REJECT\n\
         COMMIT\n"
    )
}

/// The IPv6 rules: loopback only.
pub const FENCE_V6: &str = "*filter\n:INPUT ACCEPT [0:0]\n:FORWARD DROP [0:0]\n:OUTPUT DROP [0:0]\n\
     -A OUTPUT -o lo -j ACCEPT\n-A OUTPUT -j REJECT\nCOMMIT\n";

/// The output of a docker command that must succeed.
async fn docker(cli: &str, args: &[&str]) -> anyhow::Result<String> {
    let out = tokio::process::Command::new(cli)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .await
        .with_context(|| format!("run `{cli}`; is Docker installed? Set FORGE_DOCKER to its CLI"))?;
    if !out.status.success() {
        bail!(
            "`{cli} {}` failed: {}",
            args.first().copied().unwrap_or(""),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// The host and port of the API URL.
fn api_authority(api: &str) -> anyhow::Result<(String, u16)> {
    let url = reqwest::Url::parse(api).with_context(|| format!("FORGE_API `{api}` is not a URL"))?;
    let host = url.host_str().context("FORGE_API has no host")?.to_string();
    let port = url.port_or_known_default().context("FORGE_API has no port")?;
    Ok((host, port))
}

/// The registry an image reference names, for `docker login`.
pub fn registry(image: &str) -> String {
    match image.split_once('/') {
        Some((first, _)) if first.contains(['.', ':']) || first == "localhost" => first.to_string(),
        _ => "docker.io".to_string(),
    }
}

/// A container name for a session attempt.
pub(crate) fn container_name(session: &str, attempt: i64) -> String {
    let clean: String = session
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    format!("forge-{clean}-{attempt}")
}

/// Why the docker provider cannot run this runner file, if it cannot. The server refuses these
/// claims first; this is the runner's own check.
pub fn unsupported(spec: &Map<String, Value>) -> Option<String> {
    let platform = spec.get("platform");
    let os = platform
        .and_then(|p| p.get("os"))
        .and_then(Value::as_str)
        .unwrap_or("linux");
    if os != "linux" {
        return Some(format!("the docker provider runs linux containers, not {os}"));
    }
    if spec
        .get("capabilities")
        .and_then(|c| c.get("computerUse"))
        .and_then(Value::as_bool)
        == Some(true)
    {
        return Some("the docker provider has no computer-use sandbox".into());
    }
    None
}

impl Docker {
    /// The docker command this provider runs.
    pub fn cli(&self) -> &str {
        &self.cli
    }

    pub async fn start(args: &RunnerArgs) -> anyhow::Result<Docker> {
        let cli = args.docker.clone();
        docker(&cli, &["version", "--format", "{{.Server.Version}}"])
            .await
            .context("the docker provider needs a running Docker daemon")?;
        let network = args.docker_network.clone();
        if docker(&cli, &["network", "inspect", &network]).await.is_err() {
            // Another runner on this machine may create it at the same moment.
            if let Err(e) = docker(
                &cli,
                &["network", "create", "--internal", "--label", "forge.egress=1", &network],
            )
            .await
            {
                docker(&cli, &["network", "inspect", &network]).await.map_err(|_| e)?;
            }
        }
        let internal = docker(&cli, &["network", "inspect", "-f", "{{.Internal}}", &network]).await?;
        if internal != "true" {
            bail!("the Docker network `{network}` is not internal; remove it or pass --docker-network");
        }
        let gateway: IpAddr = docker(
            &cli,
            &[
                "network",
                "inspect",
                "-f",
                "{{range .IPAM.Config}}{{.Gateway}} {{end}}",
                &network,
            ],
        )
        .await?
        .split_whitespace()
        .find_map(|g| g.parse().ok())
        .with_context(|| format!("the Docker network `{network}` has no IPv4 gateway"))?;

        let (api_host, api_port) = api_authority(&args.api)?;
        // A server listening on every address answers on the gateway, where containers could
        // reach it without the proxy.
        let probe = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            tokio::net::TcpStream::connect((gateway, api_port)),
        )
        .await;
        if matches!(probe, Ok(Ok(_))) {
            bail!(
                "something answers on {gateway}:{api_port}, the gateway of `{network}`, so containers could reach \
                 the Forge API there. Start `forge serve` with FORGE_LISTEN on one address, not 0.0.0.0"
            );
        }
        let mut addrs: Vec<IpAddr> = tokio::net::lookup_host((api_host.as_str(), api_port))
            .await
            .map(|a| a.map(|s| s.ip()).collect())
            .unwrap_or_default();
        addrs.push(gateway);
        let platform = Platform {
            hosts: vec![crate::proxy::normalize(&api_host)],
            addrs,
            allow_loopback: false,
        };
        let proxy = Proxy::start(SocketAddr::new(gateway, 0), platform)
            .await
            .with_context(|| format!("start the egress proxy on {gateway}"))?;
        eprintln!(
            "forge runner: egress proxy on {} for the `{network}` network",
            proxy.addr()
        );
        let firewall = match args.docker_firewall_image.trim() {
            "off" => {
                eprintln!(
                    "forge runner: warning: --docker-firewall-image off, so egress containers can reach every \
                     service on this machine that answers on {gateway}, and each other"
                );
                None
            }
            "" => {
                if docker(&cli, &["image", "inspect", FIREWALL_IMAGE]).await.is_err() {
                    eprintln!("forge runner: building {FIREWALL_IMAGE} for the egress fence");
                    let mut cmd = tokio::process::Command::new(&cli);
                    cmd.args(["build", "--quiet", "--tag", FIREWALL_IMAGE, "-"]);
                    if !run_quiet(cmd, FIREWALL_DOCKERFILE.as_bytes()).await? {
                        bail!(
                            "could not build {FIREWALL_IMAGE}; name an image with iptables-restore in \
                             --docker-firewall-image, or pass `off`"
                        );
                    }
                }
                Some(FIREWALL_IMAGE.to_string())
            }
            image => Some(image.to_string()),
        };
        Ok(Docker {
            cli,
            pull_always: args.pull == "always",
            network,
            proxy,
            gateway,
            firewall,
        })
    }

    /// Loads the egress fence into `container`'s network namespace.
    async fn fence(&self, container: &str, image: &str) -> anyhow::Result<()> {
        let ns = format!("container:{container}");
        let restore = |prog: &str| {
            let mut cmd = tokio::process::Command::new(&self.cli);
            cmd.args([
                "run",
                "--rm",
                "-i",
                "--network",
                &ns,
                "--cap-drop",
                "ALL",
                "--cap-add",
                "NET_ADMIN",
                "--cap-add",
                "NET_RAW",
                "--entrypoint",
                prog,
                image,
            ]);
            cmd
        };
        let v4 = fence_v4(self.gateway, self.proxy.addr().port());
        if !run_quiet(restore("iptables-restore"), v4.as_bytes()).await? {
            bail!("iptables-restore failed in {image}");
        }
        // A namespace with no IPv6 has nothing to fence; one with IPv6 must take the rules.
        if !run_quiet(restore("ip6tables-restore"), FENCE_V6.as_bytes()).await? {
            let v6 = docker(
                &self.cli,
                &[
                    "exec",
                    container,
                    "sh",
                    "-c",
                    "cat /proc/net/if_inet6 2>/dev/null | grep -v ' lo$' || true",
                ],
            )
            .await
            .unwrap_or_default();
            if !v6.trim().is_empty() {
                bail!("ip6tables-restore failed in {image}, and the container has IPv6");
            }
        }
        Ok(())
    }

    async fn pull(&self, image: &str, spec_linux: Option<&Value>, ws_parent: &Path) -> anyhow::Result<()> {
        let have = docker(&self.cli, &["image", "inspect", "-f", "{{.Id}}", image])
            .await
            .is_ok();
        if have && !self.pull_always {
            return Ok(());
        }
        let cred = spec_linux
            .and_then(|l| l.get("registryCredentialSecretName"))
            .and_then(Value::as_str);
        let Some(cred) = cred else {
            docker(&self.cli, &["pull", "--quiet", image]).await?;
            return Ok(());
        };
        let value = std::env::var(cred).ok().filter(|v| !v.is_empty()).with_context(|| {
            format!(
                "set {cred} in this runner's environment to `user:password` for the registry of {image} \
                 (registryCredentialSecretName)"
            )
        })?;
        let (user, password) = value
            .split_once(':')
            .with_context(|| format!("{cred} must be `user:password`"))?;
        // A config directory of its own, outside the workspace the container sees.
        let config: PathBuf = ws_parent.join(format!(".docker-config-{}", std::process::id()));
        std::fs::create_dir_all(&config)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o700))?;
        }
        let config_s = config.to_string_lossy().into_owned();
        let res = async {
            let mut login = tokio::process::Command::new(&self.cli)
                .args([
                    "--config",
                    &config_s,
                    "login",
                    "--username",
                    user,
                    "--password-stdin",
                    &registry(image),
                ])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()?;
            {
                use tokio::io::AsyncWriteExt;
                let mut pipe = login.stdin.take().unwrap();
                pipe.write_all(password.as_bytes()).await?;
            }
            let out = login.wait_with_output().await?;
            if !out.status.success() {
                bail!(
                    "docker login to {} failed: {}",
                    registry(image),
                    String::from_utf8_lossy(&out.stderr).trim()
                );
            }
            docker(&self.cli, &["--config", &config_s, "pull", "--quiet", image]).await?;
            Ok(())
        }
        .await;
        let _ = std::fs::remove_dir_all(&config);
        res
    }

    async fn placement(&self, image: &str, container: &str, egress: &Egress) -> Map<String, Value> {
        let digests = docker(&self.cli, &["image", "inspect", "-f", "{{json .RepoDigests}}", image])
            .await
            .ok()
            .and_then(|d| serde_json::from_str::<Vec<String>>(&d).ok())
            .unwrap_or_default();
        let id = docker(&self.cli, &["image", "inspect", "-f", "{{.Id}}", image])
            .await
            .unwrap_or_default();
        let mut p = Map::new();
        p.insert("provider".into(), json!("docker"));
        p.insert("image".into(), json!(image));
        if let Some(d) = digests.first() {
            p.insert("imageDigest".into(), json!(d));
        }
        p.insert("imageId".into(), json!(id));
        p.insert("container".into(), json!(container));
        p.insert(
            "network".into(),
            json!(match egress {
                Egress::None => "none",
                Egress::Proxy(_) => "egress-proxy",
            }),
        );
        p
    }

    pub async fn execute(&self, ctx: &Ctx, s: &types::ClaimedSession, ws: &Path, lease: &Lease, log: &Log) -> Outcome {
        let spec: Map<String, Value> = s.runner.as_ref().map(|r| r.spec.clone()).unwrap_or_default();
        if spec.is_empty() {
            return Outcome::failed(
                127,
                format!("runner `{}` has no runner file in the run's snapshot", runner_name(s)),
            );
        }
        if let Some(why) = unsupported(&spec) {
            return Outcome::failed(127, why);
        }
        let linux = spec.get("platform").and_then(|p| p.get("linux"));
        let Some(image) = linux.and_then(|l| l.get("dockerImage")).and_then(Value::as_str) else {
            return Outcome::failed(127, "the runner file has no platform.linux.dockerImage");
        };
        log.line(format!("forge runner: preparing {image} on {}", ctx.machine))
            .await;
        let pull = self.pull(image, linux, ws.parent().unwrap_or(ws));
        let pulled = tokio::select! {
            r = pull => r,
            _ = until_lost(lease.lost.clone()) => return Outcome::lost(),
        };
        if let Err(e) = pulled {
            return Outcome::failed(125, format!("could not pull {image}: {e:#}"));
        }
        let name = container_name(&s.session_id, s.attempt);
        let egress = crate::proxy::egress(s.packet.network_policy.as_ref(), &s.packet.model_hosts);
        let placement = self.placement(image, &name, &egress).await;
        let (uid, gid) = owner(ws);
        let out = self
            .run(
                ctx, s, ws, image, &name, &spec, &egress, uid, gid, lease, log, placement,
            )
            .await;
        // Whatever happened, hand the workspace back to this runner's user and remove the
        // container.
        if uid != 0 {
            let _ = docker(
                &self.cli,
                &[
                    "exec",
                    "-u",
                    "0",
                    &name,
                    "chown",
                    "-R",
                    &format!("{uid}:{gid}"),
                    WORKSPACE,
                ],
            )
            .await;
        }
        let ip = self.ip(&name).await;
        let _ = docker(&self.cli, &["rm", "--force", "--volumes", &name]).await;
        if let Some(ip) = ip {
            self.proxy.remove(ip);
        }
        out
    }

    async fn ip(&self, name: &str) -> Option<IpAddr> {
        let f = format!(
            "{{{{with index .NetworkSettings.Networks \"{}\"}}}}{{{{.IPAddress}}}}{{{{end}}}}",
            self.network
        );
        docker(&self.cli, &["inspect", "-f", &f, name]).await.ok()?.parse().ok()
    }

    #[allow(clippy::too_many_arguments)]
    async fn run(
        &self,
        ctx: &Ctx,
        s: &types::ClaimedSession,
        ws: &Path,
        image: &str,
        name: &str,
        spec: &Map<String, Value>,
        egress: &Egress,
        uid: u32,
        gid: u32,
        lease: &Lease,
        log: &Log,
        mut placement: Map<String, Value>,
    ) -> Outcome {
        let mut args: Vec<String> = vec![
            "run".into(),
            "--detach".into(),
            "--name".into(),
            name.into(),
            "--label".into(),
            format!("forge.session={}", s.session_id),
            "--label".into(),
            format!("forge.machine={}", ctx.machine),
            "--tmpfs".into(),
            format!("{SECRETS}:rw,noexec,nosuid,nodev,size=1m,mode=0700,uid={uid},gid={gid}"),
            "--volume".into(),
            format!("{}:{WORKSPACE}", ws.display()),
            "--workdir".into(),
            WORKSPACE.into(),
            "--entrypoint".into(),
            "sleep".into(),
        ];
        if let Some(shape) = spec.get("instanceShape") {
            if let Some(v) = shape.get("vcpus").and_then(Value::as_i64) {
                args.extend(["--cpus".into(), v.to_string()]);
            }
            if let Some(m) = shape.get("memoryGb").and_then(Value::as_i64) {
                args.extend(["--memory".into(), format!("{m}g")]);
            }
        }
        match egress {
            Egress::None => args.extend(["--network".into(), "none".into()]),
            Egress::Proxy(_) => {
                let url = format!("http://{}", self.proxy.addr());
                args.extend(["--network".into(), self.network.clone()]);
                for var in ["HTTP_PROXY", "HTTPS_PROXY", "http_proxy", "https_proxy"] {
                    args.extend(["--env".into(), format!("{var}={url}")]);
                }
                for var in ["NO_PROXY", "no_proxy"] {
                    args.extend(["--env".into(), format!("{var}=localhost,127.0.0.1,::1")]);
                }
            }
        }
        args.extend([image.to_string(), "infinity".into()]);
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        if let Err(e) = docker(&self.cli, &refs).await {
            return Outcome::failed(125, format!("could not start a container from {image}: {e:#}"));
        }
        if let (Egress::Proxy(_), Some(image)) = (egress, &self.firewall)
            && let Err(e) = self.fence(name, image).await
        {
            return Outcome::failed(125, format!("could not fence the container's network: {e:#}"));
        }
        if let Egress::Proxy(policy) = egress {
            match self.ip(name).await {
                Some(ip) => self.proxy.add(ip, policy.clone(), Some(log.sender())),
                None => return Outcome::failed(125, "the container has no address on the egress network"),
            }
        }

        // Secrets go to the tmpfs, one file each, readable by the agent's user only.
        let user = format!("{uid}:{gid}");
        for (secret, value) in &s.secrets {
            let mut cmd = tokio::process::Command::new(&self.cli);
            cmd.args(["exec", "-i", "-u", &user, name, "sh", "-c", "umask 077 && cat > \"$0\""])
                .arg(format!("{SECRETS}/{secret}"));
            match run_quiet(cmd, value.as_bytes()).await {
                Ok(true) => {}
                _ => return Outcome::failed(125, format!("could not write the secret {secret} to {SECRETS}")),
            }
        }

        let setup: Vec<&str> = spec
            .get("setupCommands")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        if !setup.is_empty() {
            log.line(format!("forge runner: running {} setup command(s)", setup.len()))
                .await;
            let mut cmd = tokio::process::Command::new(&self.cli);
            cmd.args(["exec", "-i", "-u", "0", "-w", WORKSPACE, name, "bash", "-e", "-s"]);
            let script = format!("{}\n", setup.join("\n"));
            match run_logged(cmd, Some(script.into_bytes()), log, lease.lost.clone()).await {
                Ok(None) => return Outcome::lost(),
                Ok(Some(st)) if st.success() => {}
                Ok(Some(st)) => {
                    return Outcome::failed(
                        st.code().unwrap_or(-1),
                        format!("setupCommands failed with exit code {}", st.code().unwrap_or(-1)),
                    );
                }
                Err(e) => return Outcome::failed(125, format!("could not run setupCommands: {e}")),
            }
        }

        if let Err(e) = working_directory(ws, s) {
            return Outcome::failed(127, format!("{e:#}"));
        }
        let relative = s.packet.instructions.working_directory.as_deref();
        if let Some(relative) = relative {
            placement.insert("workingDirectory".into(), json!(relative));
        }
        let cwd = container_directory(relative);
        if !lease.running(Some(placement)).await {
            return Outcome::lost();
        }
        let ws_env = |rel: &str| format!("{WORKSPACE}/{rel}");
        let mut env: Vec<(String, String)> = vec![
            ("FORGE_SESSION_ID".into(), s.session_id.clone()),
            ("FORGE_RUN_ID".into(), s.run_id.clone()),
            ("FORGE_FACTORY_ID".into(), s.factory.clone()),
            ("FORGE_STAGE".into(), s.stage.clone()),
            ("FORGE_SESSION_KIND".into(), kind(s)),
            ("FORGE_WORKER".into(), s.packet.worker.clone()),
            ("FORGE_MODEL".into(), model(&s.packet)),
            ("FORGE_RUNNER".into(), runner_name(s)),
            ("FORGE_WORKSPACE".into(), WORKSPACE.into()),
            ("FORGE_PACKET".into(), ws_env(".forge/packet.json")),
            ("FORGE_PROMPT".into(), ws_env(".forge/prompt.md")),
            ("FORGE_RESULT".into(), ws_env(".forge/result.json")),
            ("FORGE_SECRETS_DIR".into(), SECRETS.into()),
            ("FORGE_OS".into(), "linux".into()),
        ];
        let names: Vec<&str> = s.secrets.keys().map(String::as_str).collect();
        env.extend(crate::cloud::env(&names, |n| format!("{SECRETS}/{n}")));
        if uid != 0 {
            // The image may have no account for this user.
            env.push(("HOME".into(), "/tmp".into()));
        }
        let mut cmd = tokio::process::Command::new(&self.cli);
        cmd.args(["exec", "-i", "-u", &user, "-w", &cwd]);
        for (k, v) in &env {
            cmd.arg("--env").arg(format!("{k}={v}"));
        }
        cmd.arg(name).arg(&s.argv[0]).args(crate::claude::executor_args(
            &s.packet.executor,
            &s.argv,
            Path::new(WORKSPACE),
        ));
        match run_logged(cmd, Some(s.prompt.clone().into_bytes()), log, lease.lost.clone()).await {
            Ok(st) => exited(st, "the agent"),
            Err(e) => Outcome::failed(127, format!("could not run docker exec: {e}")),
        }
    }
}

/// The user and group that own `path`, which this runner made.
fn owner(path: &Path) -> (u32, u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let Ok(m) = std::fs::metadata(path) {
            return (m.uid(), m.gid());
        }
    }
    let _ = path;
    (0, 0)
}

async fn run_quiet(mut cmd: tokio::process::Command, stdin: &[u8]) -> std::io::Result<bool> {
    use tokio::io::AsyncWriteExt;
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let mut pipe = child.stdin.take().unwrap();
    pipe.write_all(stdin).await?;
    drop(pipe);
    Ok(child.wait().await?.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docker_agent_cwd_stays_under_its_workspace_mount() {
        assert_eq!(container_directory(None), "/workspace");
        assert_eq!(
            container_directory(Some("repos/acme/widgets/app")),
            "/workspace/repos/acme/widgets/app"
        );
    }

    #[test]
    fn the_fence_lets_out_only_loopback_and_the_proxy() {
        let v4 = fence_v4("172.18.0.1".parse().unwrap(), 41234);
        assert!(v4.contains(":OUTPUT DROP"));
        assert!(v4.contains("-A OUTPUT -o lo -j ACCEPT"));
        assert!(v4.contains("-A OUTPUT -d 172.18.0.1/32 -p tcp --dport 41234 -j ACCEPT"));
        assert_eq!(v4.matches(" -j ACCEPT").count(), 2);
        assert!(v4.ends_with("COMMIT\n"));
        assert_eq!(FENCE_V6.matches(" -j ACCEPT").count(), 1);
    }

    #[test]
    fn registries() {
        assert_eq!(registry("node:22"), "docker.io");
        assert_eq!(registry("library/node:22"), "docker.io");
        assert_eq!(registry("ghcr.io/acme/img:1"), "ghcr.io");
        assert_eq!(registry("localhost:5000/img"), "localhost:5000");
    }

    #[test]
    fn names_and_support() {
        assert_eq!(container_name("ses_a.b", 2), "forge-ses_a-b-2");
        let mac = json!({ "platform": { "os": "macos", "mac": {} } });
        assert!(unsupported(mac.as_object().unwrap()).unwrap().contains("macos"));
        let gui = json!({ "platform": { "linux": { "dockerImage": "x" } }, "capabilities": { "computerUse": true } });
        assert!(unsupported(gui.as_object().unwrap()).is_some());
        let ok = json!({ "platform": { "linux": { "dockerImage": "x" } } });
        assert!(unsupported(ok.as_object().unwrap()).is_none());
    }

    #[test]
    fn api_authorities() {
        assert_eq!(
            api_authority("https://forge.example").unwrap(),
            ("forge.example".into(), 443)
        );
        assert_eq!(
            api_authority("http://10.0.0.2:8740/").unwrap(),
            ("10.0.0.2".into(), 8740)
        );
    }
}
