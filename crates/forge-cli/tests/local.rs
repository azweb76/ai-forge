//! `forge serve` with no configuration but an executor: it serves the factory in its working
//! directory, runs its sessions on a host runner in its own process, takes `GITHUB_TOKEN` from
//! `gh auth token`, and leaves the Claude sign-in to the harness's own login.
#![cfg(unix)]

use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const FORGE: &str = env!("CARGO_BIN_EXE_forge");
const STARTER_INTENT: &str = "Plan a small command-line tool that counts words in a text file.";

const FACTORY: &str = r#"schemaVersion: "0.2.0"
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

const CLAUDE: &str = r#"#!/bin/sh
set -eu
test "$#" = 5
test "$1 $2 $3" = '-p --model sonnet'
test "$4" = '--allowedTools'
test "$5" = "Edit(/$FORGE_WORKSPACE/$FORGE_RESULT)"
test "$FORGE_RUNNER" = host
test "$FORGE_SESSION_KIND:$FORGE_STAGE" = stage:plan
test -z "${FORGE_RUNNER_TOKEN:-}"
set -- "$FORGE_SECRETS_DIR"/*
test ! -e "$1"
cat > received-prompt.md
grep -Fq 'Plan a small command-line tool that counts words in a text file.' received-prompt.md
echo '{"outputs":"1. Count the words. 2. Check against a sample file."}' > "$FORGE_RESULT"
"#;

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn executable(path: &Path, script: &str) {
    write(path, script);
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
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
    executable(&script, SCRIPT);
    let gh = root.join("gh");
    executable(&gh, GH);

    let executors = serde_json::json!({ "claude-code": [script.to_str().unwrap()] });
    let (_, log) = run_locally(root, &factory, "Say hello", |serve| {
        serve.env("FORGE_EXECUTORS", executors.to_string()).env("FORGE_GH", &gh);
    });
    assert!(
        log.contains("serving the factory in this directory as `default`"),
        "{log}"
    );
    assert!(
        log.contains("GITHUB_TOKEN and GH_TOKEN come from `gh auth token`"),
        "{log}"
    );
}

#[test]
fn starter_factory_runs_on_the_host_with_the_default_executor() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let starter = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../templates/local");
    executable(&root.join("claude"), CLAUDE);

    let (run, log) = run_locally(root, root, STARTER_INTENT, |serve| {
        serve.env("FORGE_FACTORY", starter);
    });
    assert!(log.contains("using claude-code = claude -p --model {model}"), "{log}");
    assert!(!log.contains("a factory has a Linux runner file"), "{log}");
    assert_eq!(run["visits"].as_array().unwrap().len(), 1);
    assert_eq!(run["sessions"].as_array().unwrap().len(), 1);
    assert_eq!(run["sessions"][0]["attempt"], 1);
    assert!(
        run["sessions"][0]["machine"]
            .as_str()
            .is_some_and(|name| !name.is_empty())
    );
    assert_eq!(run["visits"][0]["stage"], "plan");
    assert_eq!(
        run["visits"][0]["outputs"],
        "1. Count the words. 2. Check against a sample file."
    );
}

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn run_locally(root: &Path, cwd: &Path, intent: &str, configure: impl FnOnce(&mut Command)) -> (Value, String) {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let api = format!("http://127.0.0.1:{port}");
    let mut serve = Command::new(FORGE);
    serve
        .arg("serve")
        .current_dir(cwd)
        .env_clear()
        .env("HOME", root)
        .env("PATH", format!("{}:/usr/bin:/bin", root.display()))
        .env("FORGE_LISTEN", format!("127.0.0.1:{port}"))
        .env("FORGE_DB", root.join("forge.sqlite"))
        .env("FORGE_GH", root.join("no-gh"))
        .env("FORGE_DOCKER", root.join("no-docker"))
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    configure(&mut serve);
    let mut server = Server(serve.spawn().unwrap());
    let (send, receive) = mpsc::channel();
    let stderr = server.0.stderr.take().unwrap();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            let _ = send.send(line);
        }
    });
    let mut token = None;
    let mut log = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let line = receive
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap_or_else(|err| panic!("could not start local runner: {err}\n{}", log.join("\n")));
        if let Some(value) = line.trim().strip_prefix("forge_op_") {
            token = Some(format!("forge_op_{value}"));
            continue;
        }
        if line.trim().starts_with("forge_rn_") {
            continue;
        }
        let registered = line.contains("(local runner)") && line.contains("registered");
        log.push(line);
        if registered {
            break;
        }
    }
    drop(receive);
    let log = log.join("\n");
    assert!(log.contains("for [default/host] with the host provider"), "{log}");
    let token = token.expect("an admin token");
    let forge = |args: &[&str]| {
        let out = Command::new(FORGE)
            .args(args)
            .current_dir(root)
            .env_clear()
            .env("FORGE_API", &api)
            .env("FORGE_TOKEN", &token)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).into_owned()
    };

    let started: Value = serde_json::from_str(&forge(&["run", "start", intent, "--json"])).unwrap();
    let run = started["id"].as_str().unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let shown: Value = serde_json::from_str(&forge(&["run", "show", run, "--json"])).unwrap();
        if shown["status"] == "done" {
            return (shown, log);
        }
        assert_ne!(shown["status"], "failed", "{shown:#}");
        assert!(Instant::now() < deadline, "the run did not finish: {shown:#}");
        std::thread::sleep(Duration::from_millis(200));
    }
}
