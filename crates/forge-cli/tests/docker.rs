//! Phase 3 end to end: `forge serve` over TLS on a non-loopback address, and two docker runners
//! for the `linux` runner (one standing in for this machine, one for another machine reaching
//! FORGE_API over TLS), each taking a run of `examples/spec-driven` to a pull request in fresh
//! containers.
//!
//! The agent is a script that setupCommands installs in a small Debian image. It checks what the
//! container gets: the packet, the repositories, the secrets on a tmpfs, no runner token, no
//! route to the Forge API, and for the implementer (`networkPolicy: {}`) only its model API host,
//! through the proxy.
//!
//! Needs Docker. Without it the test passes with a note, unless FORGE_REQUIRE_DOCKER=1 (as in CI).
#![cfg(unix)]

use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const FORGE: &str = env!("CARGO_BIN_EXE_forge");
const IMAGE: &str = "debian:bookworm-slim";
const GITHUB: &str = "ghp_docker_e2e_secret";

/// The agent. `API` is replaced with the API's host and port.
const AGENT: &str = r#"#!/bin/bash
set -eu
prompt=$(cat)
case "$prompt" in *"<materials-"*) ;; *) echo "no materials block on stdin" >&2; exit 3 ;; esac
test -z "${FORGE_RUNNER_TOKEN:-}" || { echo "the runner token leaked" >&2; exit 4; }
test -z "${FORGE_TOKEN:-}" || { echo "the operator token leaked" >&2; exit 4; }
test "$FORGE_WORKSPACE" = /workspace && test "$PWD" = /workspace
test -s "$FORGE_PACKET"
test -s repos/acme/widgets/README.md
grep -q " /forge/secrets tmpfs " /proc/mounts || { echo "secrets are not on a tmpfs" >&2; exit 6; }
echo "in a container: stage=$FORGE_STAGE worker=$FORGE_WORKER model=$FORGE_MODEL runner=$FORGE_RUNNER kind=$FORGE_SESSION_KIND"
echo "token is $(cat "$FORGE_SECRETS_DIR/GITHUB_TOKEN")"
# The Forge API is out of reach: no route to it, and the proxy refuses it.
if timeout 3 bash -c 'exec 3<>/dev/tcp/API_HOST/API_PORT' 2>/dev/null; then
  echo "reached the Forge API directly" >&2; exit 7
fi
echo "no route to the Forge API"
if [ -n "${HTTPS_PROXY:-}" ]; then
  p=${HTTPS_PROXY#http://}
  exec 4<>"/dev/tcp/${p%:*}/${p##*:}"
  printf 'CONNECT API_HOST:API_PORT HTTP/1.1\r\nHost: API_HOST\r\n\r\n' >&4
  read -r status <&4
  case "$status" in *" 403 "*) echo "the proxy refused the Forge API" ;; *) echo "proxy said: $status" >&2; exit 8 ;; esac
  exec 4<&-
  # Another service on the runner's machine answers on the gateway, beside the proxy.
  if timeout 3 bash -c "exec 3<>/dev/tcp/${p%:*}/HOST_SERVICE_PORT" 2>/dev/null; then
    echo "reached another service on the gateway" >&2; exit 10
  fi
  echo "the gateway answers only the proxy"
fi
r=$FORGE_RESULT
case "$FORGE_SESSION_KIND:$FORGE_STAGE" in
  stage:intake) echo '{"outputs":"Add --dry-run.","next":"spec"}' > $r ;;
  stage:spec) echo '{"outputs":"SPEC: --dry-run writes nothing."}' > $r ;;
  routing:spec) echo '{"next":"plan"}' > $r ;;
  stage:plan) echo '{"outputs":"1. Add the flag."}' > $r ;;
  stage:implement)
    # networkPolicy {} : the proxy allows the model API host and nothing else.
    test -n "${HTTPS_PROXY:-}" || { echo "the implementer has no proxy" >&2; exit 9; }
    if timeout 3 bash -c 'exec 3<>/dev/tcp/1.1.1.1/80' 2>/dev/null; then echo "reached the internet" >&2; exit 9; fi
    p=${HTTPS_PROXY#http://}
    exec 4<>"/dev/tcp/${p%:*}/${p##*:}"
    printf 'CONNECT example.com:443 HTTP/1.1\r\nHost: example.com\r\n\r\n' >&4
    read -r status <&4
    case "$status" in *" 403 "*) ;; *) echo "the proxy let example.com through: $status" >&2; exit 9 ;; esac
    exec 4<&-
    exec 4<>"/dev/tcp/${p%:*}/${p##*:}"
    printf 'CONNECT api.anthropic.com:443 HTTP/1.1\r\nHost: api.anthropic.com\r\n\r\n' >&4
    read -t 10 -r status <&4 || true
    case "$status" in *" 403 "*) echo "the proxy refused the model API" >&2; exit 9 ;; esac
    exec 4<&-
    echo "implementing with only the model API"
    sleep 3
    printf '{"outputs":"diff on top of: %s"}' "$(head -1 repos/acme/widgets/README.md)" > $r ;;
  stage:audit) echo '{"outputs":"PASS"}' > $r ;;
  routing:audit) echo '{"next":"handoff"}' > $r ;;
  stage:handoff) echo '{"outputs":"Opened it.","pullRequest":"https://example.test/acme/widgets/pull/1"}' > $r ;;
  *) echo "unexpected $FORGE_SESSION_KIND:$FORGE_STAGE" >&2; exit 5 ;;
esac
"#;

fn docker_ready() -> bool {
    let ok = Command::new("docker")
        .args(["version", "--format", "{{.Server.Version}}"])
        .output()
        .is_ok_and(|o| o.status.success());
    if !ok && std::env::var("FORGE_REQUIRE_DOCKER").as_deref() == Ok("1") {
        panic!("FORGE_REQUIRE_DOCKER=1 but `docker version` failed");
    }
    ok
}

/// This machine's address on its outbound interface.
fn outbound_ip() -> std::net::IpAddr {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
    s.connect("192.0.2.1:9").or_else(|_| s.connect("8.8.8.8:53")).unwrap();
    let ip = s.local_addr().unwrap().ip();
    assert!(
        !ip.is_loopback() && !ip.is_unspecified(),
        "no non-loopback address: {ip}"
    );
    ip
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.test",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let t = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_tree(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), t).unwrap();
        }
    }
}

struct Server {
    child: Child,
    api: String,
    token: String,
    ca: PathBuf,
    /// The server is reached directly, not through a proxy the test machine may have.
    no_proxy: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn serve(root: &Path, factory: &Path, ip: std::net::IpAddr, port: u16) -> Server {
    let cert = rcgen::generate_simple_self_signed(vec![ip.to_string()]).unwrap();
    let (ca, key) = (root.join("cert.pem"), root.join("key.pem"));
    std::fs::write(&ca, cert.cert.pem()).unwrap();
    std::fs::write(&key, cert.signing_key.serialize_pem()).unwrap();
    let api = format!("https://{ip}:{port}");
    let executors = serde_json::json!({ "claude-code": ["fake-agent", "{model}", "{reasoningLevel}"] });
    let mut child = Command::new(FORGE)
        .arg("serve")
        .env("FORGE_LOCAL_RUNNERS", "off")
        .env("FORGE_LISTEN", format!("{ip}:{port}"))
        .env("FORGE_API", &api)
        .env("FORGE_TLS_CERT", &ca)
        .env("FORGE_TLS_KEY", &key)
        .env("FORGE_FACTORY", factory)
        .env("FORGE_DB", root.join("forge.sqlite"))
        .env("FORGE_EXECUTORS", executors.to_string())
        .env("GITHUB_TOKEN", GITHUB)
        .env("ANTHROPIC_API_KEY", "sk-docker-e2e")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
    let mut token = None;
    while let Some(Ok(line)) = lines.next() {
        if line.starts_with("forge_op_") {
            token = Some(line.trim().to_string());
        }
        if line.contains("listening on") {
            break;
        }
    }
    std::thread::spawn(move || for _ in lines {});
    let deadline = Instant::now() + Duration::from_secs(10);
    while std::net::TcpStream::connect((ip, port)).is_err() {
        assert!(Instant::now() < deadline, "forge serve did not come up");
        std::thread::sleep(Duration::from_millis(50));
    }
    Server {
        child,
        api,
        token: token.expect("an operator token"),
        ca,
        no_proxy: format!("{ip},localhost,127.0.0.1"),
    }
}

fn forge(s: &Server, args: &[&str], envs: &[(&str, &str)]) -> (i32, String, String) {
    let out = Command::new(FORGE)
        .args(args)
        .env("FORGE_API", &s.api)
        .env("FORGE_TOKEN", &s.token)
        .env("FORGE_CA_CERT", &s.ca)
        .env("NO_PROXY", &s.no_proxy)
        .env("no_proxy", &s.no_proxy)
        .envs(envs.iter().copied())
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn show(s: &Server, run: &str) -> Value {
    let (code, out, err) = forge(s, &["run", "show", run, "--json"], &[]);
    assert_eq!(code, 0, "{err}");
    serde_json::from_str(&out).unwrap()
}

struct Runner<'a> {
    server: &'a Server,
    token: String,
    machine: &'static str,
    workdir: PathBuf,
    repo_url: String,
}

impl Runner<'_> {
    fn command(&self) -> Command {
        let mut c = Command::new(FORGE);
        c.args([
            "agent",
            "--once",
            "--provider",
            "docker",
            "--name",
            "linux",
            "--machine",
            self.machine,
        ])
        .arg("--workdir")
        .arg(&self.workdir)
        .env("FORGE_API", &self.server.api)
        .env("FORGE_CA_CERT", &self.server.ca)
        .env("NO_PROXY", &self.server.no_proxy)
        .env("no_proxy", &self.server.no_proxy)
        .env("FORGE_RUNNER_TOKEN", &self.token)
        .env("FORGE_RUNNER_ALLOWED_EXECUTABLES", "fake-agent")
        .env("FORGE_AGENT_REPO_URL", &self.repo_url)
        .env_remove("FORGE_TOKEN");
        c
    }

    /// Runs one session and expects it accepted.
    fn step(&self) {
        let out = self.command().output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        assert!(err.contains("accepted"), "{err}");
    }

    /// Takes a fresh run to done. The implement session is watched while it runs.
    fn run_to_done(&self, s: &Server, intent: &str) -> Value {
        let (code, out, err) = forge(s, &["run", "start", intent, "--json"], &[]);
        assert_eq!(code, 0, "{err}");
        let id = serde_json::from_str::<Value>(&out).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        // intake, spec; then the freeze gate.
        self.step();
        self.step();
        assert_eq!(show(s, &id)["status"], "gated");
        let (code, _, err) = forge(s, &["run", "answer", &id, "freeze", "approved"], &[]);
        assert_eq!(code, 0, "{err}");
        // routing on spec, plan.
        self.step();
        self.step();

        // implement: watch it go preparing, running, finished, with its log readable while it
        // runs.
        let child = self
            .command()
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut seen: Vec<String> = Vec::new();
        let mut log_while_running = String::new();
        let deadline = Instant::now() + Duration::from_secs(120);
        let session = loop {
            assert!(
                Instant::now() < deadline,
                "the implement session did not finish: {seen:?}"
            );
            let r = show(s, &id);
            let imp = r["sessions"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["stage"] == "implement")
                .cloned();
            if let Some(imp) = imp {
                let st = imp["status"].as_str().unwrap().to_string();
                if seen.last() != Some(&st) {
                    seen.push(st.clone());
                }
                if st == "running" && !log_while_running.contains("implementing") {
                    let (_, out, _) = forge(s, &["run", "log", imp["id"].as_str().unwrap()], &[]);
                    log_while_running = out;
                }
                if st == "finished" || st == "failed" {
                    break imp;
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        let out = child.wait_with_output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success() && err.contains("accepted"), "{err}");
        assert_eq!(session["status"], "finished", "{session:#}");
        let order: Vec<&str> = seen
            .iter()
            .map(String::as_str)
            .filter(|s| ["preparing", "running", "finished"].contains(s))
            .collect();
        assert_eq!(order, ["preparing", "running", "finished"], "statuses seen: {seen:?}");
        assert!(
            log_while_running.contains("implementing with only the model API"),
            "{log_while_running}"
        );

        // audit, routing on audit, handoff.
        for _ in 0..3 {
            self.step();
        }
        let r = show(s, &id);
        assert_eq!(r["status"], "done", "{r:#}");
        assert_eq!(r["pullRequest"], "https://example.test/acme/widgets/pull/1");
        r
    }
}

#[test]
fn docker_runners_here_and_over_tls_take_the_example_to_a_pull_request() {
    if !docker_ready() {
        eprintln!("docker is not available; skipping (set FORGE_REQUIRE_DOCKER=1 to fail instead)");
        return;
    }
    let have = Command::new("docker")
        .args(["image", "inspect", IMAGE])
        .output()
        .unwrap();
    if !have.status.success() {
        let pulled = Command::new("docker")
            .args(["pull", "--quiet", IMAGE])
            .output()
            .unwrap();
        assert!(pulled.status.success(), "{}", String::from_utf8_lossy(&pulled.stderr));
    }

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let src = root.join("src");
    std::fs::create_dir_all(&src).unwrap();
    git(&src, &["init", "-q"]);
    std::fs::write(src.join("README.md"), "first widget\n").unwrap();
    git(&src, &["add", "."]);
    git(&src, &["commit", "-q", "-m", "first widget"]);
    let srv = root.join("srv/acme");
    std::fs::create_dir_all(&srv).unwrap();
    git(
        root,
        &[
            "clone",
            "-q",
            "--bare",
            src.to_str().unwrap(),
            srv.join("widgets.git").to_str().unwrap(),
        ],
    );

    let ip = outbound_ip();
    let factory = root.join("factory");
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/spec-driven"),
        &factory,
    );
    // The example's linux runner, with a small image whose setup installs the fake agent.
    // A service on this machine listening on every address, which egress containers must not
    // reach through the network's gateway.
    let host_service = std::net::TcpListener::bind(("0.0.0.0", 0)).unwrap();
    let agent = AGENT.replace("API_HOST", &ip.to_string()).replace(
        "HOST_SERVICE_PORT",
        &host_service.local_addr().unwrap().port().to_string(),
    );
    let mut setup = String::from("cat > /usr/local/bin/fake-agent <<'AGENT'\n");
    setup.push_str(&agent);
    setup.push_str("AGENT\nchmod 755 /usr/local/bin/fake-agent\nsleep 1\n");
    let runner = serde_json::json!({
        "description": "test image",
        "platform": { "os": "linux", "linux": { "dockerImage": IMAGE } },
        "instanceShape": { "vcpus": 1, "memoryGb": 1 },
        "setupCommands": [setup],
    });
    // The implementer gets only its model API host.
    let worker = factory.join("workers/implementer/worker.md");
    let text = std::fs::read_to_string(&worker).unwrap();
    std::fs::write(&worker, text.replacen("---\n", "---\nnetworkPolicy: {}\n", 1)).unwrap();

    let port = std::net::TcpListener::bind((ip, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let yaml = serde_json::to_string(&runner)
        .unwrap()
        .replace("API_PORT", &port.to_string());
    std::fs::write(factory.join("runners/linux.yaml"), yaml).unwrap();
    let s = serve(root, &factory, ip, port);

    let (code, out, err) = forge(&s, &["validate"], &[]);
    assert_eq!(code, 0, "{out}{err}");
    // `forge runner token linux` binds a token to the linux runner.
    let (code, token, err) = forge(&s, &["runner", "token", "linux"], &[]);
    assert_eq!(code, 0, "{err}");
    let token = token.trim().to_string();
    assert!(token.starts_with("forge_rn_"), "{token}");
    assert!(err.contains("not shown again"), "{err}");

    let repo_url = format!("file://{}/srv/{{owner}}/{{name}}.git", root.display());
    let here = Runner {
        server: &s,
        token: token.clone(),
        machine: "this-machine",
        workdir: root.join("here"),
        repo_url: repo_url.clone(),
    };
    let there = Runner {
        server: &s,
        token,
        machine: "other-machine",
        workdir: root.join("there"),
        repo_url,
    };

    for (runner, intent) in [(&here, "Add --dry-run here"), (&there, "Add --dry-run there")] {
        let r = runner.run_to_done(&s, intent);
        let implement = r["visits"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["stage"] == "implement")
            .unwrap();
        assert_eq!(implement["outputs"], "diff on top of: first widget");
        let sessions = r["sessions"].as_array().unwrap();
        let imp = sessions.iter().find(|x| x["stage"] == "implement").unwrap();
        assert!(imp["machine"].as_str().unwrap().contains(runner.machine), "{imp:#}");
        assert_eq!(imp["runner"], "linux");
        assert_eq!(imp["placement"]["provider"], "docker");
        // `{}` still reaches the model API, so the implementer sits behind the proxy.
        assert_eq!(imp["placement"]["network"], "egress-proxy");
        assert!(
            imp["placement"]["imageDigest"].as_str().unwrap().contains("sha256:"),
            "{imp:#}"
        );
        let intake = sessions.iter().find(|x| x["stage"] == "intake").unwrap();
        assert_eq!(intake["placement"]["network"], "egress-proxy");
        // Fresh containers: every session names its own.
        let mut containers: Vec<&str> = sessions
            .iter()
            .map(|x| x["placement"]["container"].as_str().unwrap())
            .collect();
        containers.sort();
        containers.dedup();
        assert_eq!(containers.len(), sessions.len());

        let (_, log, _) = forge(&s, &["run", "log", intake["id"].as_str().unwrap()], &[]);
        assert!(
            log.contains("in a container: stage=intake worker=foreman model=sonnet runner=linux"),
            "{log}"
        );
        assert!(log.contains("token is [secret:GITHUB_TOKEN]"), "{log}");
        assert!(!log.contains(GITHUB));
        assert!(log.contains("the proxy refused the Forge API"), "{log}");
        assert!(log.contains("the gateway answers only the proxy"), "{log}");
        assert!(log.contains("forge egress: refused"), "{log}");
        assert_eq!(std::fs::read_dir(runner.workdir.join("sessions")).unwrap().count(), 0);
    }

    // No container is left behind.
    let out = Command::new("docker")
        .args(["ps", "--all", "--quiet", "--filter", "label=forge.machine=this-machine"])
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).trim().is_empty());
}
