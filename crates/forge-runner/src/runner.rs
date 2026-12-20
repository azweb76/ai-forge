//! The claim loop, and what every session needs whatever its provider: the workspace, the lease,
//! the log, and the result.

use crate::api::{body, describe, status};
use crate::client::{self, types};
use crate::docker::Docker;
use anyhow::{Context, bail};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, watch};

pub const ALLOWED_ENV: &str = "FORGE_RUNNER_ALLOWED_EXECUTABLES";
pub const REPO_URL_ENV: &str = "FORGE_AGENT_REPO_URL";
const DEFAULT_REPO_URL: &str = "https://{host}/{owner}/{name}.git";
const CHUNK_BYTES: usize = 32 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Provider {
    /// Run each session as a child process on this machine.
    Host,
    /// Run each session in a fresh container from the runner file's image.
    Docker,
}

impl Provider {
    pub fn as_str(self) -> &'static str {
        match self {
            Provider::Host => "host",
            Provider::Docker => "docker",
        }
    }
}

/// An operating system a runner can advertise (phase 8).
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Os {
    Linux,
    Macos,
    Windows,
}

impl Os {
    pub fn as_str(self) -> &'static str {
        match self {
            Os::Linux => "linux",
            Os::Macos => "macos",
            Os::Windows => "windows",
        }
    }

    /// The OS this binary runs on.
    pub fn current() -> Os {
        match std::env::consts::OS {
            "macos" => Os::Macos,
            "windows" => Os::Windows,
            _ => Os::Linux,
        }
    }
}

/// What this machine advertises in `registerRunner`, and checks each claimed session against.
#[derive(Clone, Debug)]
pub struct Platform {
    pub os: Os,
    pub arch: String,
    pub mac_version: Option<String>,
    pub computer_use: bool,
}

impl Platform {
    pub fn capabilities(&self) -> Value {
        let mut c = json!({ "os": self.os.as_str(), "arch": self.arch, "computerUse": self.computer_use });
        if let Some(v) = &self.mac_version {
            c["macVersion"] = json!(v);
        }
        c
    }

    /// Why this machine refuses a session, if it does: the runner file asks for another OS,
    /// architecture or macOS version, or for computer use this machine did not register.
    pub fn refuses(&self, s: &types::ClaimedSession) -> Option<String> {
        let name = runner_name(s);
        let want = s.platform.as_ref();
        let os = want
            .and_then(|p| serde_json::to_value(p.os).ok())
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_else(|| "linux".into());
        if os != self.os.as_str() {
            return Some(format!(
                "provider error: runners/{name}.yaml asks for {os}, and this runner advertised {}",
                self.os.as_str()
            ));
        }
        if let Some(arch) = want
            .and_then(|p| p.arch)
            .and_then(|a| serde_json::to_value(a).ok())
            .and_then(|v| v.as_str().map(str::to_string))
            && arch != self.arch
        {
            return Some(format!(
                "provider error: runners/{name}.yaml asks for {arch}, and this runner advertised {}",
                self.arch
            ));
        }
        if let Some(v) = want.and_then(|p| p.mac.as_ref()).and_then(|m| m.version.as_deref()) {
            match &self.mac_version {
                Some(have) if have == v || have.starts_with(&format!("{v}.")) => {}
                Some(have) => {
                    return Some(format!(
                        "provider error: runners/{name}.yaml asks for macOS {v}, and this runner advertised {have}"
                    ));
                }
                None => {
                    return Some(format!(
                        "provider error: runners/{name}.yaml asks for macOS {v}, and this runner advertised no version"
                    ));
                }
            }
        }
        let computer_use = s.capabilities.as_ref().and_then(|c| c.computer_use).unwrap_or(false);
        if computer_use && !self.computer_use {
            return Some(format!(
                "provider error: runners/{name}.yaml asks for capabilities.computerUse, which this runner did not register"
            ));
        }
        None
    }
}

/// The macOS version of this machine, from `sw_vers`.
fn detect_mac_version() -> Option<String> {
    let out = std::process::Command::new("sw_vers")
        .arg("-productVersion")
        .output()
        .ok()?;
    let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !v.is_empty()).then_some(v)
}

#[derive(clap::Args, Clone, Debug)]
pub struct RunnerArgs {
    /// Base URL of `forge serve`.
    #[arg(long, env = "FORGE_API", default_value = "http://127.0.0.1:8740")]
    pub api: String,
    /// The runner token for every --name: the `host` token `forge serve` printed, or one from
    /// `forge runner token <name>`.
    #[arg(long, env = "FORGE_RUNNER_TOKEN", hide_env_values = true)]
    pub token: Option<String>,
    /// A PEM file with the CA that signed the server's TLS certificate, when it is not a public CA.
    #[arg(long, env = "FORGE_CA_CERT")]
    pub ca_cert: Option<PathBuf>,
    /// How this machine runs sessions.
    #[arg(long, value_enum, default_value = "host")]
    pub provider: Provider,
    /// This machine's name in listRunners. Defaults to $HOSTNAME.
    #[arg(long)]
    pub machine: Option<String>,
    /// Runner names this machine serves. `host` also serves stages with no runner. Defaults to
    /// `host` for the host provider; the docker provider needs at least one.
    #[arg(long = "name")]
    pub names: Vec<String>,
    /// Where session workspaces go.
    #[arg(long, default_value = ".forge-agent")]
    pub workdir: PathBuf,
    /// Run at most one session, then exit. Exits at once when nothing is ready.
    #[arg(long)]
    pub once: bool,
    /// Seconds between claims when nothing is ready.
    #[arg(long, default_value_t = 2)]
    pub poll_seconds: u64,
    /// Keep each session's workspace after it finishes.
    #[arg(long)]
    pub keep_workspaces: bool,
    /// The Docker CLI (docker provider).
    #[arg(long, env = "FORGE_DOCKER", default_value = "docker")]
    pub docker: String,
    /// When to pull the runner's image (docker provider): `missing` pulls an image this machine
    /// does not have, `always` pulls before every session.
    #[arg(long, value_parser = ["missing", "always"], default_value = "missing")]
    pub pull: String,
    /// The internal Docker network containers join when their policy allows some egress.
    #[arg(long, default_value = "forge-egress")]
    pub docker_network: String,
    /// The image whose `iptables-restore` fences each egress container to the proxy (docker
    /// provider). Empty: build `forge-egress-firewall` from Alpine once. `off`: no fence, so
    /// containers can reach every service on this machine that answers on the network's gateway.
    #[arg(long, env = "FORGE_RUNNER_DOCKER_FIREWALL_IMAGE", default_value = "")]
    pub docker_firewall_image: String,
    /// The OS this machine runs sessions on, advertised at registration. Defaults to this
    /// machine's own. The runner refuses a session whose runner file asks for another.
    #[arg(long, value_enum)]
    pub os: Option<Os>,
    /// The CPU architecture to advertise, `x86_64` or `aarch64`. Defaults to this machine's.
    #[arg(long, value_parser = ["x86_64", "aarch64"])]
    pub arch: Option<String>,
    /// The macOS version to advertise, such as 15.2. Defaults to `sw_vers` on a Mac.
    #[arg(long)]
    pub mac_version: Option<String>,
    /// Register the computer-use capability: this machine gives sessions a desktop and GUI
    /// tooling. Without it the runner refuses sessions that ask for `capabilities.computerUse`.
    #[arg(long)]
    pub computer_use: bool,
    /// PowerShell for Windows `setupCommands` (host provider).
    #[arg(long, env = "FORGE_POWERSHELL", default_value = "pwsh")]
    pub powershell: String,
}

/// Programs the runner may start, from `FORGE_RUNNER_ALLOWED_EXECUTABLES` (comma-separated).
pub fn allowed_executables(var: Option<&str>) -> anyhow::Result<Vec<String>> {
    let list: Vec<String> = var
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if list.is_empty() {
        bail!(
            "set {ALLOWED_ENV} to the programs sessions may run, comma-separated (for example: claude,codex); \
             the runner starts nothing else"
        );
    }
    Ok(list)
}

/// The clone URL for a repository, from `FORGE_AGENT_REPO_URL`.
pub fn repo_url(template: &str, code_forge: &str, owner: &str, name: &str) -> String {
    let host = match code_forge {
        "github" => "github.com",
        "gitlab" => "gitlab.com",
        "bitbucket" => "bitbucket.org",
        other => other,
    };
    template
        .replace("{host}", host)
        .replace("{codeForge}", code_forge)
        .replace("{owner}", owner)
        .replace("{name}", name)
}

/// A path the server sent must stay inside the workspace.
pub fn inside(root: &Path, rel: &str) -> anyhow::Result<PathBuf> {
    let p = Path::new(rel);
    if p.is_absolute() || p.components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
        bail!("the path `{rel}` is not a plain relative path");
    }
    Ok(root.join(p))
}

/// Resolves the claimed working directory after checkout (and again after setup).
pub(crate) fn working_directory(ws: &Path, s: &types::ClaimedSession) -> anyhow::Result<PathBuf> {
    let Some(relative) = s.packet.instructions.working_directory.as_deref() else {
        return Ok(ws.to_path_buf());
    };
    let [repo] = s.repositories.as_slice() else {
        bail!("a checkout working directory requires exactly one repository");
    };
    checkout_directory(ws, &repo.path, relative)
}

fn checkout_directory(ws: &Path, repo: &str, relative: &str) -> anyhow::Result<PathBuf> {
    // The packet's relative metadata paths assume that every component contributes one real
    // directory level. Refuse symlinks even when they point elsewhere inside the checkout.
    if !relative.split('/').all(|part| {
        !part.is_empty()
            && !matches!(part, "." | "..")
            && !part.eq_ignore_ascii_case(".git")
            && !part.contains(['\\', ':', '\0'])
    }) {
        bail!("the working directory `{relative}` is not a plain checkout path");
    }
    let directory = inside(ws, relative)?;
    let repo = inside(ws, repo)?;
    if repo == ws || !directory.starts_with(&repo) {
        bail!("the working directory `{relative}` leaves the checkout");
    }
    let mut at = ws.to_path_buf();
    for part in relative.split('/') {
        at.push(part);
        let meta = std::fs::symlink_metadata(&at).with_context(|| format!("working directory `{relative}`"))?;
        if !meta.is_dir() {
            bail!("the working directory `{relative}` must consist of real directories");
        }
    }
    Ok(directory)
}

fn stage_skills(forge: &Path, skills: &[types::Skill]) -> anyhow::Result<()> {
    let dir = forge.join("skills");
    std::fs::create_dir(&dir)?;
    for (index, skill) in skills.iter().enumerate() {
        let dir = dir.join(index.to_string());
        std::fs::create_dir(&dir)?;
        std::fs::write(dir.join("SKILL.md"), &skill.content)?;
        for (relative, content) in &skill.references {
            if !relative.starts_with("references/") || relative.contains(['\\', ':', '\0']) {
                bail!("invalid skill reference path `{relative}`");
            }
            let file = inside(&dir, relative)?;
            std::fs::create_dir_all(file.parent().expect("skill reference has a parent"))?;
            use std::io::Write;
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(file)?
                .write_all(content.as_bytes())?;
        }
    }
    Ok(())
}

pub fn secret_name_ok(n: &str) -> bool {
    !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// What one session needs besides its claim.
pub struct Ctx {
    pub client: client::Client,
    pub api: String,
    pub allowed: Vec<String>,
    pub repo_template: String,
    /// Whether `FORGE_AGENT_REPO_URL` was set. It then wins over the code host's clone URL.
    pub repo_template_set: bool,
    pub workdir: PathBuf,
    pub keep: bool,
    pub machine: String,
    pub docker: Option<Docker>,
    pub platform: Platform,
    pub powershell: String,
    pub cloud: crate::cloud::Endpoints,
    pub http: reqwest::Client,
}

pub async fn run(args: RunnerArgs, program: &str) -> anyhow::Result<std::process::ExitCode> {
    let token = args
        .token
        .clone()
        .filter(|t| !t.trim().is_empty())
        .context("set FORGE_RUNNER_TOKEN to the runner token for every --name")?;
    let allowed = allowed_executables(std::env::var(ALLOWED_ENV).ok().as_deref())?;
    run_with(args, token, allowed, None, program).await
}

/// Runs like [`run`], with the token and allowlist given rather than read from the environment.
/// With `reregister`, the runner registers again at that interval, so a runner that `forge serve`
/// starts beside itself picks up factories and runner files added while it runs.
pub async fn run_with(
    mut args: RunnerArgs,
    token: String,
    allowed: Vec<String>,
    reregister: Option<Duration>,
    program: &str,
) -> anyhow::Result<std::process::ExitCode> {
    if args.names.is_empty() {
        match args.provider {
            Provider::Host => args.names.push("host".into()),
            Provider::Docker => bail!("pass --name with the runner name this machine serves, such as linux"),
        }
    }
    let machine = args
        .machine
        .clone()
        .or_else(|| std::env::var("HOSTNAME").ok())
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(|| "host".to_string());
    let os = args.os.unwrap_or_else(Os::current);
    if args.provider == Provider::Docker && (os != Os::Linux || args.computer_use) {
        bail!("the docker provider runs linux containers only; drop --os and --computer-use, or use --provider host");
    }
    let platform = Platform {
        os,
        arch: args.arch.clone().unwrap_or_else(|| std::env::consts::ARCH.to_string()),
        mac_version: args.mac_version.clone().filter(|v| !v.trim().is_empty()).or_else(|| {
            (os == Os::Macos && Os::current() == Os::Macos)
                .then(detect_mac_version)
                .flatten()
        }),
        computer_use: args.computer_use,
    };
    std::fs::create_dir_all(args.workdir.join("sessions"))
        .with_context(|| format!("create {}", args.workdir.display()))?;
    let docker = match args.provider {
        Provider::Host => None,
        Provider::Docker => Some(Docker::start(&args).await?),
    };
    let ctx = Ctx {
        client: crate::api::client(&args.api, &token, args.ca_cert.as_deref())?,
        api: args.api.clone(),
        allowed,
        repo_template: std::env::var(REPO_URL_ENV)
            .ok()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_REPO_URL.to_string()),
        repo_template_set: std::env::var(REPO_URL_ENV).is_ok_and(|v| !v.trim().is_empty()),
        workdir: std::fs::canonicalize(&args.workdir)?,
        keep: args.keep_workspaces,
        machine: machine.clone(),
        docker,
        platform,
        powershell: args.powershell.clone(),
        cloud: crate::cloud::Endpoints::from_env(),
        http: crate::cloud::client()?,
    };
    let register: types::RegisterRunnerRequest = body(json!({
        "machine": machine,
        "names": args.names,
        "provider": args.provider.as_str(),
        "capabilities": ctx.platform.capabilities(),
    }))?;
    let reg = ctx
        .client
        .register_runner(&register)
        .await
        .map_err(|e| describe(&ctx.api, e))?
        .into_inner();
    let mut registered_at = std::time::Instant::now();
    let mut serving = reg.names.clone();
    eprintln!(
        "{program}: {} registered as {} for [{}] with the {} provider on {}{}; lease {}s; running {}",
        reg.machine,
        reg.machine_id,
        reg.names.join(", "),
        args.provider.as_str(),
        ctx.platform.os.as_str(),
        if ctx.platform.computer_use {
            " with computer use"
        } else {
            ""
        },
        reg.lease_seconds,
        ctx.allowed.join(", ")
    );
    let lease = Duration::from_secs(reg.lease_seconds.max(3) as u64);
    let claim: types::ClaimRequest = body(json!({ "machineId": reg.machine_id }))?;
    let idle = Duration::from_secs(args.poll_seconds.max(1));
    loop {
        if let Some(every) = reregister
            && registered_at.elapsed() >= every
        {
            registered_at = std::time::Instant::now();
            match ctx.client.register_runner(&register).await {
                Ok(r) => {
                    let r = r.into_inner();
                    if r.names != serving {
                        eprintln!("{program}: now serving [{}]", r.names.join(", "));
                        serving = r.names;
                    }
                }
                Err(e) => eprintln!("{program}: registering again failed: {:#}", describe(&ctx.api, e)),
            }
        }
        let got = tokio::select! {
            r = ctx.client.claim_session(&claim) => r,
            _ = tokio::signal::ctrl_c() => return Ok(std::process::ExitCode::SUCCESS),
        };
        let got = match got {
            Ok(g) => Some(g.into_inner()),
            Err(e) if matches!(&e, client::Error::ErrorResponse(rv) if rv.status().as_u16() == 422) => {
                // The provider cannot run this session's runner file. The server keeps the
                // session ready and records why; another provider may take it.
                let detail = crate::api::problem(e)
                    .await
                    .and_then(|(_, p)| p.get("detail").and_then(Value::as_str).map(str::to_string))
                    .unwrap_or_else(|| "the server refused the claim".into());
                eprintln!("{program}: {detail}");
                if args.once {
                    return Ok(std::process::ExitCode::from(3));
                }
                None
            }
            Err(e) => return Err(describe(&ctx.api, e)),
        };
        match got {
            Some(got) if got.claimed && got.session.is_some() => {
                if let Err(e) = ctx.session(got.session.unwrap(), lease, program).await {
                    eprintln!("{program}: {e:#}");
                }
                if args.once {
                    return Ok(std::process::ExitCode::SUCCESS);
                }
            }
            _ if args.once => {
                eprintln!("{program}: no session is ready");
                return Ok(std::process::ExitCode::SUCCESS);
            }
            _ => {
                tokio::select! {
                    _ = tokio::time::sleep(idle) => {}
                    _ = tokio::signal::ctrl_c() => return Ok(std::process::ExitCode::SUCCESS),
                }
            }
        }
    }
}

/// What came of an attempt.
pub struct Outcome {
    pub exit_code: i32,
    pub error: Option<String>,
    /// The lease was lost (stale, or the run was cancelled); nothing is submitted.
    pub lost: bool,
}

impl Outcome {
    pub fn failed(code: i32, e: impl std::fmt::Display) -> Outcome {
        Outcome {
            exit_code: code,
            error: Some(e.to_string()),
            lost: false,
        }
    }

    pub fn lost() -> Outcome {
        Outcome {
            exit_code: -1,
            error: None,
            lost: true,
        }
    }
}

/// The lease on one session: heartbeats from the claim until the result, and the state the
/// runner reports on them.
pub struct Lease {
    client: client::Client,
    session: String,
    lease_id: String,
    running: Arc<AtomicBool>,
    lost_tx: Arc<watch::Sender<bool>>,
    pub lost: watch::Receiver<bool>,
    task: tokio::task::JoinHandle<()>,
}

impl Lease {
    pub fn start(client: &client::Client, s: &types::ClaimedSession, lease: Duration) -> Lease {
        let (lost_tx, lost) = watch::channel(false);
        let lost_tx = Arc::new(lost_tx);
        let running: Arc<AtomicBool> = Arc::default();
        let every = (lease / 3).max(Duration::from_secs(1));
        let (c, sid, lid, rep, tx) = (
            client.clone(),
            s.session_id.clone(),
            s.lease_id.clone(),
            running.clone(),
            lost_tx.clone(),
        );
        let task = tokio::spawn(async move {
            let mut tick = tokio::time::interval(every);
            tick.tick().await;
            loop {
                tick.tick().await;
                if !beat(&c, &sid, &lid, rep.load(Ordering::Relaxed), None).await {
                    let _ = tx.send(true);
                    return;
                }
            }
        });
        Lease {
            client: client.clone(),
            session: s.session_id.clone(),
            lease_id: s.lease_id.clone(),
            running,
            lost_tx,
            lost,
            task,
        }
    }

    /// Reports that the session is running, and where.
    pub async fn running(&self, placement: Option<Map<String, Value>>) -> bool {
        self.running.store(true, Ordering::Relaxed);
        let ok = beat(&self.client, &self.session, &self.lease_id, true, placement).await;
        if !ok {
            let _ = self.lost_tx.send(true);
        }
        ok
    }

    pub fn is_lost(&self) -> bool {
        *self.lost.borrow()
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// One heartbeat. False when the lease is gone.
async fn beat(
    c: &client::Client,
    sid: &str,
    lease_id: &str,
    running: bool,
    placement: Option<Map<String, Value>>,
) -> bool {
    let mut req = json!({ "leaseId": lease_id });
    if running {
        req["status"] = json!("running");
    }
    if let Some(p) = placement {
        req["placement"] = Value::Object(p);
    }
    let Ok(req) = serde_json::from_value::<types::HeartbeatRequest>(req) else {
        return true;
    };
    let r = c.heartbeat_session(sid, &req).await;
    !matches!(status(&r), Some(404 | 409))
}

/// Waits until the lease is lost.
pub async fn until_lost(mut rx: watch::Receiver<bool>) {
    loop {
        if *rx.borrow_and_update() {
            return;
        }
        if rx.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

/// Aborts its task when dropped.
struct Aborting(tokio::task::JoinHandle<()>);

impl Drop for Aborting {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Where renewed credentials go: the host workspace's secrets directory, or the container's
/// tmpfs.
enum SecretSink {
    Host(PathBuf),
    Docker { cli: String, container: String },
}

impl SecretSink {
    async fn write(&self, name: &str, value: &str) -> anyhow::Result<()> {
        match self {
            SecretSink::Host(dir) => {
                // Write beside it, then rename, so a reader never sees half a file.
                let tmp = dir.join(format!(".{name}.new"));
                std::fs::write(&tmp, value)?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
                }
                std::fs::rename(&tmp, dir.join(name))?;
            }
            SecretSink::Docker { cli, container } => {
                // Overwrite in place: the file keeps its owner and mode.
                let mut child = tokio::process::Command::new(cli)
                    .args(["exec", "-i", "-u", "0", container, "sh", "-c", "cat > \"$0\""])
                    .arg(format!("{}/{name}", crate::docker::SECRETS))
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()?;
                if let Some(mut stdin) = child.stdin.take() {
                    stdin.write_all(value.as_bytes()).await?;
                }
                if !child.wait().await?.success() {
                    bail!("could not write {name} in the container");
                }
            }
        }
        Ok(())
    }
}

/// Renews a session's cloud credentials before they expire.
struct Renew {
    client: client::Client,
    http: reqwest::Client,
    endpoints: crate::cloud::Endpoints,
    session: String,
    lease: String,
    sink: SecretSink,
    redact: Redact,
}

impl Renew {
    async fn run(self, log: mpsc::Sender<String>) {
        let every = crate::cloud::refresh_every();
        let mut wait = every;
        loop {
            tokio::time::sleep(wait).await;
            match self.once().await {
                Ok(()) => {
                    let _ = log.send("forge runner: renewed the cloud credentials".into()).await;
                    wait = every;
                }
                Err(e) => {
                    let _ = log
                        .send(format!("forge runner: could not renew the cloud credentials: {e:#}"))
                        .await;
                    wait = every.min(Duration::from_secs(60));
                }
            }
        }
    }

    async fn once(&self) -> anyhow::Result<()> {
        let req: types::RenewCloudIdentityRequest = serde_json::from_value(json!({ "leaseId": self.lease }))?;
        let id = self
            .client
            .renew_cloud_identity(&self.session, &req)
            .await
            .map_err(|e| anyhow::anyhow!("renewCloudIdentity: {e}"))?
            .into_inner()
            .cloud_identity;
        let creds = crate::cloud::exchange(&self.http, &self.endpoints, &self.session, &id).await?;
        {
            let mut r = self.redact.lock().unwrap_or_else(|e| e.into_inner());
            for (name, value) in &creds {
                if name != crate::cloud::AWS_CONFIG {
                    r.push((name.clone(), value.clone()));
                }
            }
        }
        for (name, value) in &creds {
            if name != crate::cloud::AWS_CONFIG {
                self.sink.write(name, value).await?;
            }
        }
        Ok(())
    }
}

/// The session log: lines are batched into chunks and appended in order.
pub struct Log {
    tx: Option<mpsc::Sender<String>>,
    task: tokio::task::JoinHandle<()>,
}

impl Log {
    /// `redact` holds `(name, value)` pairs the runner made itself, such as cloud credentials,
    /// which the server does not know to redact. Their values are replaced with `[secret:NAME]`.
    pub fn start(
        client: &client::Client,
        s: &types::ClaimedSession,
        lost: watch::Receiver<bool>,
        redact: Redact,
    ) -> Log {
        let (tx, mut rx) = mpsc::channel::<String>(256);
        let (client, sid, lease_id) = (client.clone(), s.session_id.clone(), s.lease_id.clone());
        let task = tokio::spawn(async move {
            let mut seq: i64 = 0;
            let mut buf = String::new();
            let mut done = false;
            while !done {
                let flush = tokio::time::sleep(Duration::from_millis(500));
                tokio::pin!(flush);
                loop {
                    tokio::select! {
                        line = rx.recv() => match line {
                            Some(l) => {
                                buf.push_str(&l);
                                buf.push('\n');
                                if buf.len() >= CHUNK_BYTES { break; }
                            }
                            None => { done = true; break; }
                        },
                        _ = &mut flush => break,
                    }
                }
                while !buf.is_empty() && !*lost.borrow() {
                    let mut end = buf.len().min(60_000);
                    while !buf.is_char_boundary(end) {
                        end -= 1;
                    }
                    let raw: String = buf.drain(..end).collect();
                    let chunk = {
                        let r = redact.lock().unwrap_or_else(|e| e.into_inner());
                        redacted(raw, &r)
                    };
                    let req = json!({ "leaseId": lease_id, "seq": seq, "chunk": chunk });
                    let Ok(req) = serde_json::from_value::<types::LogChunkRequest>(req) else {
                        break;
                    };
                    let r = client.append_session_log(&sid, &req).await;
                    if matches!(status(&r), Some(404 | 409)) {
                        break;
                    }
                    seq += 1;
                }
                buf.clear();
            }
        });
        Log { tx: Some(tx), task }
    }

    pub fn sender(&self) -> mpsc::Sender<String> {
        self.tx.clone().expect("the log is open")
    }

    pub async fn line(&self, l: impl Into<String>) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(l.into()).await;
        }
    }

    /// Sends what is left and waits for it.
    pub async fn finish(mut self) {
        self.tx.take();
        let _ = (&mut self.task).await;
    }
}

/// Values the runner made itself, such as cloud credentials, that the log and the result must not
/// show. Renewed credentials join it while the session runs.
pub type Redact = Arc<std::sync::Mutex<Vec<(String, String)>>>;

/// Replaces each value in `redact` with `[secret:NAME]`.
pub fn redacted(mut text: String, redact: &[(String, String)]) -> String {
    for (name, value) in redact {
        // The whole value, and each line's value: `key = value` as in a credentials file, or
        // `"Key": "value",` as in credential_process JSON.
        let parts = value.lines().filter_map(|l| {
            let (_, v) = l.split_once('=').or_else(|| l.split_once(':'))?;
            Some(v.trim().trim_end_matches(',').trim_matches('"'))
        });
        for part in std::iter::once(value.trim()).chain(parts) {
            if part.len() >= 8 && text.contains(part) {
                text = text.replace(part, &format!("[secret:{name}]"));
            }
        }
    }
    text
}

/// Runs `cmd` with `stdin`, sends its output lines to the log, and kills it when the lease is
/// lost. `Ok(None)` means it was killed for that.
pub async fn run_logged(
    mut cmd: tokio::process::Command,
    stdin: Option<Vec<u8>>,
    log: &Log,
    lost: watch::Receiver<bool>,
) -> std::io::Result<Option<ExitStatus>> {
    cmd.stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = cmd.spawn()?;
    if let (Some(mut pipe), Some(bytes)) = (child.stdin.take(), stdin) {
        tokio::spawn(async move {
            let _ = pipe.write_all(&bytes).await;
            let _ = pipe.shutdown().await;
        });
    }
    let mut readers = Vec::new();
    for stream in [
        child
            .stdout
            .take()
            .map(|o| Box::new(o) as Box<dyn tokio::io::AsyncRead + Unpin + Send>),
        child
            .stderr
            .take()
            .map(|o| Box::new(o) as Box<dyn tokio::io::AsyncRead + Unpin + Send>),
    ]
    .into_iter()
    .flatten()
    {
        let tx = log.sender();
        readers.push(tokio::spawn(async move {
            let mut lines = BufReader::new(stream).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if tx.send(line).await.is_err() {
                    break;
                }
            }
        }));
    }
    let res = tokio::select! {
        st = child.wait() => Some(st?),
        _ = until_lost(lost) => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            None
        }
    };
    for r in readers {
        let _ = r.await;
    }
    Ok(res)
}

/// The outcome of a finished process.
pub fn exited(st: Option<ExitStatus>, what: &str) -> Outcome {
    match st {
        None => Outcome::lost(),
        Some(st) => Outcome {
            exit_code: st.code().unwrap_or(-1),
            error: st.code().is_none().then(|| format!("{what} was killed by a signal")),
            lost: false,
        },
    }
}

/// The model a session runs with: the `default` executor's model, else the harness's.
pub fn model(p: &types::Packet) -> String {
    p.model
        .clone()
        .or_else(|| {
            serde_json::to_value(&p.harness)
                .ok()
                .and_then(|h| h.get("model").and_then(Value::as_str).map(str::to_string))
        })
        .unwrap_or_default()
}

pub fn kind(s: &types::ClaimedSession) -> String {
    serde_json::to_value(s.kind)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

pub fn runner_name(s: &types::ClaimedSession) -> String {
    s.runner
        .as_ref()
        .map(|r| r.name.clone())
        .or_else(|| s.packet.runner.clone())
        .unwrap_or_else(|| "host".into())
}

impl Ctx {
    async fn session(&self, s: types::ClaimedSession, lease: Duration, program: &str) -> anyhow::Result<()> {
        let ws = self
            .workdir
            .join("sessions")
            .join(format!("{}-{}", s.session_id, s.attempt));
        eprintln!(
            "{program}: {} session {} on `{}` (run {}, attempt {}, runner {})",
            kind(&s),
            s.session_id,
            s.stage,
            s.run_id,
            s.attempt,
            runner_name(&s),
        );
        let mut s = s;
        let lease = Lease::start(&self.client, &s, lease);
        // Phase 8: the platform check and the cloud exchange come before anything else, and a
        // failure in either fails the attempt as a provider error.
        let mut early = self.platform.refuses(&s);
        let mut redact = Vec::new();
        if early.is_none()
            && let Some(id) = s.cloud_identity.take()
        {
            match crate::cloud::exchange(&self.http, &self.cloud, &s.session_id, &id).await {
                Ok(creds) => {
                    for (name, value) in creds {
                        if s.secrets.contains_key(&name) {
                            early = Some(format!(
                                "provider error: the session declares the secret {name}, which the runner sets for cloud credentials"
                            ));
                            break;
                        }
                        redact.push((name.clone(), value.clone()));
                        s.secrets.insert(name, value);
                    }
                }
                Err(e) => early = Some(format!("provider error: could not get cloud credentials: {e:#}")),
            }
        }
        let had_cloud = !redact.is_empty();
        // Phase 10: every git token the claim carries is redacted from the log and the result.
        for g in &s.git_credentials {
            let label = format!("git:{}/{}/{}", g.host, g.owner, g.name);
            if let Some(r) = &g.read {
                redact.push((label.clone(), r.token.clone()));
            }
            if let Some(p) = &g.push {
                redact.push((format!("{label}:push"), p.token.clone()));
            }
        }
        let redact: Redact = Arc::new(std::sync::Mutex::new(redact));
        let log = Log::start(&self.client, &s, lease.lost.clone(), redact.clone());
        // Renew the cloud credentials while the session runs.
        let _refresh = (early.is_none() && had_cloud).then(|| {
            let sink = match &self.docker {
                Some(d) => SecretSink::Docker {
                    cli: d.cli().to_string(),
                    container: crate::docker::container_name(&s.session_id, s.attempt),
                },
                None => SecretSink::Host(ws.join(".forge/secrets")),
            };
            let renew = Renew {
                client: self.client.clone(),
                http: self.http.clone(),
                endpoints: self.cloud.clone(),
                session: s.session_id.clone(),
                lease: s.lease_id.clone(),
                sink,
                redact: redact.clone(),
            };
            Aborting(tokio::spawn(renew.run(log.sender())))
        });
        let mut starts = Vec::new();
        let mut plans: Vec<crate::push::Plan> = Vec::new();
        let outcome = match early {
            Some(why) => {
                eprintln!("{program}: {why}");
                log.line(format!("forge runner: {why}")).await;
                Outcome::failed(125, why)
            }
            None => match self.prepare(&s, &ws, &lease).await {
                Err(e) => Outcome::failed(127, format!("{e:#}")),
                Ok(_) if lease.is_lost() => Outcome::lost(),
                Ok((st, pl)) => {
                    starts = st;
                    plans = pl;
                    if let Some(directory) = &s.packet.instructions.working_directory {
                        log.line(format!("forge runner: starting in {directory}")).await;
                    }
                    match &self.docker {
                        None => crate::host::execute(self, &s, &ws, &lease, &log).await,
                        Some(d) => d.execute(self, &s, &ws, &lease, &log).await,
                    }
                }
            },
        };
        // Phase 10: after a clean exit, the runner pushes the run's branch with the write token.
        let mut pushed = Vec::new();
        let outcome = if outcome.exit_code == 0 && !outcome.lost && !lease.is_lost() && !plans.is_empty() {
            let r = redact.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let scratch = self
                .workdir
                .join("push")
                .join(format!("{}-{}", s.session_id, s.attempt));
            let mut failed = None;
            for (i, plan) in plans.iter().enumerate() {
                match crate::push::push(plan, &scratch.join(i.to_string())).await {
                    Ok(Some(head)) => {
                        log.line(format!(
                            "forge runner: pushed {} to {} at {head}",
                            plan.branch,
                            redacted(plan.url.clone(), &r)
                        ))
                        .await;
                        pushed.push(json!({
                            "host": plan.host,
                            "owner": plan.owner,
                            "name": plan.name,
                            "branch": plan.branch,
                            "headCommit": head,
                        }));
                    }
                    Ok(None) => {
                        log.line(format!(
                            "forge runner: {} has no new commits; nothing pushed",
                            plan.branch
                        ))
                        .await;
                    }
                    Err(e) => {
                        failed = Some(redacted(format!("{e:#}"), &r));
                        break;
                    }
                }
            }
            let _ = std::fs::remove_dir_all(&scratch);
            match failed {
                Some(e) => Outcome::failed(1, format!("the runner could not push the branch: {e}")),
                None => outcome,
            }
        } else {
            outcome
        };
        drop(_refresh);
        log.finish().await;
        let lost = outcome.lost || lease.is_lost();
        let result = if lost {
            None
        } else {
            let r = redact.lock().unwrap_or_else(|e| e.into_inner()).clone();
            // A stage session's commits go with its result, for the judges.
            let diff = if kind(&s) == "stage" && outcome.exit_code == 0 {
                crate::diff::committed(&starts).await
            } else {
                None
            };
            Some(self.submit(&s, &ws, outcome, diff, &pushed, &r).await)
        };
        drop(lease);
        if !self.keep {
            let _ = std::fs::remove_dir_all(&ws);
        }
        match result {
            None => eprintln!(
                "{program}: the lease on {} was lost; nothing was submitted",
                s.session_id
            ),
            Some(Ok(a)) => eprintln!(
                "{program}: {} {}{}; run {}",
                s.session_id,
                serde_json::to_value(a.outcome)?.as_str().unwrap_or("?"),
                a.detail.map(|d| format!(" ({d})")).unwrap_or_default(),
                serde_json::to_value(a.run_status)?.as_str().unwrap_or("?"),
            ),
            Some(Err(e)) => return Err(e),
        }
        Ok(())
    }

    /// The workspace on this machine: the repositories, the packet and the prompt. The host
    /// provider also writes the secrets here; the docker provider puts them on a tmpfs.
    /// Returns each repository's starting commit.
    async fn prepare(
        &self,
        s: &types::ClaimedSession,
        ws: &Path,
        lease: &Lease,
    ) -> anyhow::Result<(Vec<crate::diff::Start>, Vec<crate::push::Plan>)> {
        let program = s.argv.first().context("the session has an empty argv")?;
        if !self.allowed.iter().any(|a| a == program) {
            bail!("`{program}` is not in {ALLOWED_ENV}; the runner did not start it");
        }
        if !s.missing_secrets.is_empty() {
            bail!("the server's environment does not set {}", s.missing_secrets.join(", "));
        }
        if let Some(bad) = s.secrets.keys().find(|n| !secret_name_ok(n)) {
            bail!("the secret name `{bad}` is not a plain name");
        }
        let forge = ws.join(".forge");
        std::fs::create_dir_all(&forge)?;
        if !std::fs::symlink_metadata(&forge)?.is_dir() {
            bail!("the workspace metadata directory must be a real directory");
        }
        let mut starts = Vec::new();
        let mut plans = Vec::new();
        for r in &s.repositories {
            let dest = inside(ws, &r.path)?;
            std::fs::create_dir_all(dest.parent().unwrap())?;
            // Phase 10: the code host's clone URL and the session's git credentials.
            let cred = s.git_credentials.iter().find(|g| g.path == r.path);
            let url = match (&r.clone_url, cred) {
                _ if self.repo_template_set => repo_url(&self.repo_template, &r.code_forge, &r.owner, &r.name),
                (Some(u), _) => u.clone(),
                (None, Some(g)) => g.clone_url.clone(),
                (None, None) => repo_url(&self.repo_template, &r.code_forge, &r.owner, &r.name),
            };
            let read = cred.and_then(|g| g.read.as_ref()).map(|t| crate::push::Basic {
                username: t.username.clone(),
                token: t.token.clone(),
            });
            let clone = crate::push::clone(&url, &dest, read.as_ref());
            let out = tokio::select! {
                o = clone => o,
                _ = until_lost(lease.lost.clone()) => return Ok((starts, plans)),
            };
            if let Err(e) = out {
                let r2: Vec<(String, String)> = read.iter().map(|b| ("git".to_string(), b.token.clone())).collect();
                bail!("{}/{}: {}", r.owner, r.name, redacted(format!("{e:#}"), &r2));
            }
            // A benchmark trial pins the commit to start from, in place of the default branch.
            if let Some(rev) = r.revision.as_deref().filter(|v| !v.is_empty()) {
                if rev.starts_with('-') || !rev.chars().all(|c| c.is_ascii_alphanumeric() || "._/".contains(c)) {
                    bail!(
                        "the revision `{rev}` for {}/{} is not a plain commit or ref",
                        r.owner,
                        r.name
                    );
                }
                let checkout = tokio::process::Command::new("git")
                    .arg("-C")
                    .arg(&dest)
                    .args(["checkout", "--quiet", "--detach", rev, "--"])
                    .env("GIT_TERMINAL_PROMPT", "0")
                    .stdin(Stdio::null())
                    .kill_on_drop(true)
                    .output();
                let out = tokio::select! {
                    o = checkout => o.context("run git")?,
                    _ = until_lost(lease.lost.clone()) => return Ok((starts, plans)),
                };
                if !out.status.success() {
                    bail!(
                        "git checkout {rev} in {}/{} failed: {}",
                        r.owner,
                        r.name,
                        String::from_utf8_lossy(&out.stderr).trim()
                    );
                }
            }
            // A contributing session works on the run's branch: the pushed one from an earlier
            // visit, or a new one.
            let mut remote_head = None;
            if let Some(p) = cred.and_then(|g| g.push.as_ref()) {
                let auth = crate::push::Basic {
                    username: p.username.clone(),
                    token: p.token.clone(),
                };
                // With FORGE_AGENT_REPO_URL set, the branch lives where the clone came from.
                let push_url = if self.repo_template_set {
                    url.clone()
                } else {
                    p.url.clone()
                };
                remote_head = crate::push::checkout(&dest, &push_url, &p.branch, &auth)
                    .await
                    .map_err(|e| anyhow::anyhow!(redacted(format!("{e:#}"), &[("git".into(), p.token.clone())])))?;
                let start = crate::diff::head(&dest).await.unwrap_or_default();
                plans.push(crate::push::Plan {
                    dir: dest.clone(),
                    host: cred.map(|g| g.host.clone()).unwrap_or_default(),
                    owner: r.owner.clone(),
                    name: r.name.clone(),
                    url: push_url,
                    branch: p.branch.clone(),
                    base: p.base.clone(),
                    auth,
                    remote_head: remote_head.clone(),
                    start,
                });
            }
            let _ = remote_head;
            if let Some(commit) = crate::diff::head(&dest).await {
                starts.push(crate::diff::Start {
                    dir: dest,
                    label: format!("{}/{}", r.owner, r.name),
                    commit,
                });
            }
        }
        working_directory(ws, s)?;
        if s.packet.instructions.skill_catalog == Some(true) {
            stage_skills(&forge, &s.packet.instructions.skills)?;
        }
        std::fs::write(forge.join("packet.json"), serde_json::to_vec_pretty(&s.packet)?)?;
        std::fs::write(forge.join("prompt.md"), &s.prompt)?;
        let _ = std::fs::remove_file(forge.join("result.json"));
        Ok((starts, plans))
    }

    async fn submit(
        &self,
        s: &types::ClaimedSession,
        ws: &Path,
        o: Outcome,
        diff: Option<String>,
        pushed: &[Value],
        redact: &[(String, String)],
    ) -> anyhow::Result<types::ResultAccepted> {
        let mut req = json!({ "leaseId": s.lease_id, "exitCode": o.exit_code });
        if !pushed.is_empty() {
            req["pushed"] = Value::Array(pushed.to_vec());
        }
        if let Some(d) = diff {
            req["diff"] = Value::String(redacted(d, redact));
        }
        let mut error = o.error.map(|e| redacted(e, redact));
        match std::fs::read(ws.join(".forge/result.json")) {
            Ok(bytes) => match serde_json::from_slice::<Value>(
                redacted(String::from_utf8_lossy(&bytes).into_owned(), redact).as_bytes(),
            )
            .map_err(|e| e.to_string())
            .and_then(|v| serde_json::from_value::<types::SessionResult>(v).map_err(|e| e.to_string()))
            {
                Ok(r) => req["result"] = serde_json::to_value(r)?,
                Err(e) => error = Some(format!("result.json does not match the contract: {e}")),
            },
            Err(_) if o.exit_code == 0 && error.is_none() => {
                error = Some("the process wrote no .forge/result.json".into());
            }
            Err(_) => {}
        }
        if let Some(mut e) = error {
            if e.len() > 4000 {
                let mut end = 4000;
                while !e.is_char_boundary(end) {
                    end -= 1;
                }
                e.truncate(end);
            }
            req["error"] = Value::String(e);
        }
        let req: types::SessionResultRequest = body(req)?;
        let r = self.client.submit_session_result(&s.session_id, &req).await;
        if status(&r) == Some(409) {
            bail!("the server refused the result for {}: the lease is stale", s.session_id);
        }
        Ok(r.map_err(|e| describe(&self.api, e))?.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkout_directory_requires_real_confined_paths_and_skills_stage_outside_it() {
        let root = std::env::temp_dir().join(format!(
            "forge-runner-context-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap()
        ));
        let repo = "repos/acme/widgets";
        let checkout = root.join(repo);
        let forge = root.join(".forge");
        std::fs::create_dir_all(checkout.join("app")).unwrap();
        std::fs::create_dir(&forge).unwrap();
        assert_eq!(checkout_directory(&root, repo, repo).unwrap(), checkout);
        assert_eq!(
            checkout_directory(&root, repo, "repos/acme/widgets/app").unwrap(),
            checkout.join("app")
        );
        assert!(checkout_directory(&root, repo, "repos/acme/widgets/../widgets").is_err());
        assert!(checkout_directory(&root, repo, ".forge").is_err());
        assert!(checkout_directory(&root, repo, "repos/acme/widgets/missing").is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&forge, checkout.join("metadata")).unwrap();
            assert!(checkout_directory(&root, repo, "repos/acme/widgets/metadata").is_err());
        }

        let skill: types::Skill = serde_json::from_value(json!({
            "name": "review",
            "scope": "worker",
            "content": "Review skill body",
            "references": {"references/rules.md": "review rules"}
        }))
        .unwrap();
        stage_skills(&forge, &[skill]).unwrap();
        assert_eq!(
            std::fs::read_to_string(forge.join("skills/0/SKILL.md")).unwrap(),
            "Review skill body"
        );
        assert_eq!(
            std::fs::read_to_string(forge.join("skills/0/references/rules.md")).unwrap(),
            "review rules"
        );
        assert!(!checkout.join(".forge").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn allowlist_is_required() {
        assert!(allowed_executables(None).is_err());
        assert!(allowed_executables(Some(" , ")).is_err());
        assert_eq!(
            allowed_executables(Some("claude, /bin/sh")).unwrap(),
            ["claude", "/bin/sh"]
        );
    }

    #[test]
    fn a_judges_label_survives_the_result_contract() {
        let r: types::SessionResult = serde_json::from_value(json!({ "label": "approve" })).unwrap();
        assert_eq!(serde_json::to_value(r).unwrap()["label"], "approve");
    }

    #[test]
    fn runner_made_secrets_are_redacted() {
        let r = vec![(
            "FORGE_AWS_CREDENTIALS".to_string(),
            "[default]\naws_access_key_id = ASIAEXAMPLEKEY\naws_secret_access_key = s3cr3tv4lue\n".to_string(),
        )];
        let out = redacted("key ASIAEXAMPLEKEY and s3cr3tv4lue in [default]".into(), &r);
        assert_eq!(
            out,
            "key [secret:FORGE_AWS_CREDENTIALS] and [secret:FORGE_AWS_CREDENTIALS] in [default]"
        );
    }

    #[test]
    fn credential_process_json_is_redacted() {
        let r = vec![(
            "FORGE_AWS_CREDENTIALS".to_string(),
            "{\n  \"Version\": 1,\n  \"AccessKeyId\": \"ASIAEXAMPLEKEY\",\n  \"SecretAccessKey\": \"s3cr3tv4lue\"\n}\n"
                .to_string(),
        )];
        let out = redacted("ASIAEXAMPLEKEY s3cr3tv4lue Version".into(), &r);
        assert_eq!(
            out,
            "[secret:FORGE_AWS_CREDENTIALS] [secret:FORGE_AWS_CREDENTIALS] Version"
        );
    }

    #[test]
    fn repo_urls() {
        assert_eq!(
            repo_url(DEFAULT_REPO_URL, "github", "acme", "w"),
            "https://github.com/acme/w.git"
        );
        assert_eq!(
            repo_url("file:///srv/{owner}/{name}.git", "github", "acme", "w"),
            "file:///srv/acme/w.git"
        );
    }

    #[test]
    fn paths_stay_inside() {
        let root = Path::new("/ws");
        assert!(inside(root, "repos/acme/w").is_ok());
        assert!(inside(root, "../x").is_err());
        assert!(inside(root, "/etc").is_err());
    }
}
