//! `forge serve`, `forge run` and `forge agent` end to end on `examples/spec-driven`, with a shell
//! script as the agent and a local bare repository as `acme/widgets`.
#![cfg(unix)]

use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const FORGE: &str = env!("CARGO_BIN_EXE_forge");
const GITHUB: &str = "ghp_e2e_secret_value";

/// Answers each session by its kind and stage, and checks what the agent gave it.
const SCRIPT: &str = r#"#!/bin/sh
set -eu
prompt=$(cat)
case "$prompt" in *"<materials-"*) ;; *) echo "no materials block on stdin" >&2; exit 3 ;; esac
test -z "${FORGE_RUNNER_TOKEN:-}" || { echo "the runner token leaked" >&2; exit 4; }
test -s .forge/packet.json
test -d repos/acme/widgets/.git
echo "model=$1 effort=$2 $FORGE_SESSION_KIND $FORGE_STAGE"
echo "token is $(cat "$FORGE_SECRETS_DIR/GITHUB_TOKEN")"
r=.forge/result.json
case "$FORGE_SESSION_KIND:$FORGE_STAGE" in
  stage:intake) echo '{"outputs":"Add --dry-run.","next":"spec"}' > $r ;;
  stage:spec) echo '{"outputs":"SPEC: --dry-run writes nothing."}' > $r ;;
  routing:spec) echo '{"next":"plan"}' > $r ;;
  stage:plan) echo '{"outputs":"1. Add the flag."}' > $r ;;
  stage:implement)
    head=$(git -C repos/acme/widgets log --format=%s -1)
    echo "dry run" > repos/acme/widgets/dry.txt
    git -C repos/acme/widgets add dry.txt
    git -C repos/acme/widgets -c user.name=agent -c user.email=agent@example.test commit -q -m "Add --dry-run"
    printf '{"outputs":"diff on top of: %s"}' "$head" > $r ;;
  stage:audit) echo '{"outputs":"PASS"}' > $r ;;
  routing:audit) echo '{"next":"handoff"}' > $r ;;
  stage:handoff) echo '{"outputs":"Opened it.","pullRequest":"https://example.test/acme/widgets/pull/1"}' > $r ;;
  *) echo "unexpected $FORGE_SESSION_KIND:$FORGE_STAGE" >&2; exit 5 ;;
esac
"#;

struct Server {
    child: Child,
    api: String,
    token: String,
    runner: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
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

fn serve(factory: &Path, db: &Path, script: &Path) -> Server {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let executors = serde_json::json!({
        "claude-code": ["/bin/sh", script.to_str().unwrap(), "{model}", "{reasoningLevel}"]
    });
    let mut child = Command::new(FORGE)
        .arg("serve")
        .env("FORGE_LOCAL_RUNNERS", "off")
        .env("FORGE_LISTEN", format!("127.0.0.1:{port}"))
        .env("FORGE_FACTORY", factory)
        .env("FORGE_DB", db)
        .env("FORGE_EXECUTORS", executors.to_string())
        .env("GITHUB_TOKEN", GITHUB)
        .env("ANTHROPIC_API_KEY", "sk-e2e")
        .env_remove("FORGE_API")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
    let (mut token, mut runner) = (None, None);
    while let Some(Ok(line)) = lines.next() {
        if line.starts_with("forge_op_") {
            token = Some(line.trim().to_string());
        }
        if line.starts_with("forge_rn_") {
            runner = Some(line.trim().to_string());
        }
        if line.contains("listening on") {
            break;
        }
    }
    std::thread::spawn(move || for _ in lines {});
    let deadline = Instant::now() + Duration::from_secs(10);
    while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(Instant::now() < deadline, "forge serve did not come up");
        std::thread::sleep(Duration::from_millis(50));
    }
    Server {
        child,
        api: format!("http://127.0.0.1:{port}"),
        token: token.expect("an operator token"),
        runner: runner.expect("a runner token"),
    }
}

fn forge(s: &Server, args: &[&str], envs: &[(&str, &str)]) -> (i32, String, String) {
    let out = Command::new(FORGE)
        .args(args)
        .env("FORGE_API", &s.api)
        .env("FORGE_TOKEN", &s.token)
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

#[test]
fn an_agent_runs_the_example_to_a_pull_request() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    // acme/widgets as a bare repository with one commit.
    let src = root.join("src");
    std::fs::create_dir_all(&src).unwrap();
    git(&src, &["init", "-q"]);
    std::fs::write(src.join("README.md"), "widgets\n").unwrap();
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

    let factory = root.join("factory");
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/spec-driven"),
        &factory,
    );
    // This test runs everything on the `host` runner; tests/docker.rs runs `linux`.
    let f = factory.join("factory.yaml");
    let text = std::fs::read_to_string(&f).unwrap();
    std::fs::write(&f, text.replace("\n  runner: linux\n", "\n")).unwrap();
    let script: PathBuf = root.join("fake-agent.sh");
    std::fs::write(&script, SCRIPT).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let s = serve(&factory, &root.join("forge.sqlite"), &script);

    let (code, out, err) = forge(&s, &["run", "start", "Add a --dry-run flag", "--json"], &[]);
    assert_eq!(code, 0, "{err}");
    let run: Value = serde_json::from_str(&out).unwrap();
    let id = run["id"].as_str().unwrap().to_string();

    let workdir = root.join("agent");
    let repo_url = format!("file://{}/srv/{{owner}}/{{name}}.git", root.display());
    let agent = |allowed: &str| {
        forge(
            &s,
            &[
                "agent",
                "--once",
                "--machine",
                "ci",
                "--workdir",
                workdir.to_str().unwrap(),
            ],
            &[
                ("FORGE_RUNNER_TOKEN", s.runner.as_str()),
                ("FORGE_RUNNER_ALLOWED_EXECUTABLES", allowed),
                ("FORGE_AGENT_REPO_URL", repo_url.as_str()),
            ],
        )
    };

    // A program outside the allowlist is never started; the attempt fails and the session waits.
    let (code, _, err) = agent("claude");
    assert_eq!(code, 0, "{err}");
    let r = show(&s, &id);
    assert!(
        r["sessions"][0]["error"]
            .as_str()
            .unwrap()
            .contains("FORGE_RUNNER_ALLOWED_EXECUTABLES"),
        "{r:#}"
    );
    assert_eq!(r["visits"][0]["attempts"], 1);

    // intake, then spec, then the freeze gate holds the run.
    for _ in 0..2 {
        let (code, _, err) = agent("/bin/sh");
        assert_eq!(code, 0, "{err}");
        assert!(err.contains("accepted"), "{err}");
    }
    let r = show(&s, &id);
    assert_eq!(r["status"], "gated", "{r:#}");
    let (_, _, err) = agent("/bin/sh");
    assert!(err.contains("no session is ready"), "{err}");
    let (code, out, err) = forge(&s, &["run", "answer", &id, "freeze", "approved"], &[]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("running"), "{out}");

    // routing on spec, plan, implement, audit, routing on audit, handoff.
    for _ in 0..6 {
        let (code, _, err) = agent("/bin/sh");
        assert_eq!(code, 0, "{err}");
        assert!(err.contains("accepted"), "{err}");
    }
    let r = show(&s, &id);
    assert_eq!(r["status"], "done", "{r:#}");
    assert_eq!(r["pullRequest"], "https://example.test/acme/widgets/pull/1");
    let implement = r["visits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["stage"] == "implement")
        .unwrap();
    assert_eq!(implement["outputs"], "diff on top of: first widget");
    // The runner sent what implement committed; no other stage committed anything.
    assert!(implement["diffBytes"].as_i64().unwrap() > 0, "{implement:#}");
    let mut others = r["visits"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|v| v["stage"] != "implement");
    assert!(others.all(|v| v.get("diffBytes").is_none()), "{r:#}");

    // The log has the script's output with the secret redacted.
    let session = r["sessions"][0]["id"].as_str().unwrap();
    let (code, out, err) = forge(&s, &["run", "log", session], &[]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("model=sonnet effort= stage intake"), "{out}");
    assert!(out.contains("token is [secret:GITHUB_TOKEN]"), "{out}");
    assert!(!out.contains(GITHUB));
    let plan = r["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["stage"] == "plan")
        .unwrap();
    let (_, out, _) = forge(&s, &["run", "log", plan["id"].as_str().unwrap()], &[]);
    assert!(out.contains("effort=high"), "{out}");

    // Workspaces are removed after each session, and the listing shows the run.
    assert_eq!(std::fs::read_dir(workdir.join("sessions")).unwrap().count(), 0);
    let (_, out, _) = forge(&s, &["run", "list"], &[]);
    assert!(out.contains(&id) && out.contains("done"), "{out}");
}
