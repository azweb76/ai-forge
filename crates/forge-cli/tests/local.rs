//! `forge serve` with no configuration but an executor: it serves the factory in its working
//! directory, runs its sessions on a host runner in its own process, takes `GITHUB_TOKEN` from
//! `gh auth token`, and leaves the Claude sign-in to the harness's own login.
#![cfg(unix)]

use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const FORGE: &str = env!("CARGO_BIN_EXE_forge");

const FACTORY: &str = r#"schemaVersion: "0.1"
name: Local
description: One stage, on the host.
repositories: []
secrets: [ANTHROPIC_API_KEY, GITHUB_TOKEN]
workerDefaults:
  secrets: [GITHUB_TOKEN]
  harness:
    type: claude-code
    model: sonnet
    auth:
      source: secret
      secretName: ANTHROPIC_API_KEY
blueprint:
  worker: greeter
  start:
    to: greet
  stages:
    greet:
      worker: greeter
      description: Say hello.
      outputs: A greeting.
      prompt:
        file: stages/greet.md
      to: end
"#;

/// `gh auth token`, signed in.
const GH: &str = "#!/bin/sh\ntest \"$1 $2\" = \"auth token\" && echo gho_from_gh\n";

const SCRIPT: &str = r#"#!/bin/sh
set -eu
cat > /dev/null
test "$(cat "$FORGE_SECRETS_DIR/GITHUB_TOKEN")" = gho_from_gh
test ! -e "$FORGE_SECRETS_DIR/ANTHROPIC_API_KEY"
echo "hello from $FORGE_SESSION_KIND:$FORGE_STAGE"
echo '{"outputs":"hello"}' > .forge/result.json
"#;

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn serve_runs_sessions_with_no_runner_of_its_own() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let factory = root.join("factory");
    write(&factory.join("factory.yaml"), FACTORY);
    write(
        &factory.join("workers/greeter/worker.md"),
        "---\ndescription: Says hello.\nworkerRole: foreman\n---\nSay hello.\n",
    );
    write(&factory.join("stages/greet.md"), "Say hello.\n");
    let script = root.join("fake-agent.sh");
    write(&script, SCRIPT);
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let gh = root.join("gh");
    write(&gh, GH);
    std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();

    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let executors = serde_json::json!({ "claude-code": [script.to_str().unwrap()] });
    // No FORGE_FACTORY, no runner token, no allowlist: the defaults.
    let mut child = Command::new(FORGE)
        .arg("serve")
        .current_dir(&factory)
        .env("FORGE_LISTEN", format!("127.0.0.1:{port}"))
        .env("FORGE_DB", root.join("forge.sqlite"))
        .env("FORGE_EXECUTORS", executors.to_string())
        .env("FORGE_GH", &gh)
        .env_remove("GITHUB_TOKEN")
        .env_remove("GH_TOKEN")
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("FORGE_FACTORY")
        .env_remove("FORGE_API")
        .env_remove("FORGE_LOCAL_RUNNERS")
        .env_remove("FORGE_RUNNER_ALLOWED_EXECUTABLES")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
    let mut token = None;
    let mut log = Vec::new();
    while let Some(Ok(line)) = lines.next() {
        if line.starts_with("forge_op_") {
            token = Some(line.trim().to_string());
        }
        let registered = line.contains("(local runner)") && line.contains("registered");
        log.push(line);
        if registered {
            break;
        }
    }
    std::thread::spawn(move || for _ in lines {});
    let log = log.join("\n");
    assert!(
        log.contains("serving the factory in this directory as `default`"),
        "{log}"
    );
    assert!(log.contains("for [default/host] with the host provider"), "{log}");
    assert!(
        log.contains("GITHUB_TOKEN and GH_TOKEN come from `gh auth token`"),
        "{log}"
    );
    let token = token.expect("an admin token");
    let api = format!("http://127.0.0.1:{port}");
    let forge = |args: &[&str]| {
        let out = Command::new(FORGE)
            .args(args)
            .env("FORGE_API", &api)
            .env("FORGE_TOKEN", &token)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).into_owned()
    };

    let started: Value = serde_json::from_str(&forge(&["run", "start", "Say hello", "--json"])).unwrap();
    let run = started["id"].as_str().unwrap().to_string();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let shown: Value = serde_json::from_str(&forge(&["run", "show", &run, "--json"])).unwrap();
        if shown["status"] == "done" {
            break;
        }
        assert!(Instant::now() < deadline, "the run did not finish: {shown:#}");
        std::thread::sleep(Duration::from_millis(200));
    }
    let _ = child.kill();
    let _ = child.wait();
}
