//! Phase 10 end to end: `forge serve`, `forge code-host put`, `forge run start --repo` with a
//! repository the factory does not list, and `forge agent`, whose runner pushes the run's branch
//! with the code host's token while the agent only commits.
#![cfg(unix)]

use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const FORGE: &str = env!("CARGO_BIN_EXE_forge");
const GITHUB: &str = "ghp_e2e_secret_value";
const HOST_TOKEN: &str = "glpat-host-token-value";

/// Answers each session. Implement commits on the branch the runner checked out and never pushes.
const SCRIPT: &str = r#"#!/bin/sh
set -eu
cat > /dev/null
r=.forge/result.json
# No write token reaches the agent: not in the environment, not in a secret file.
if env | grep -q "glpat-host"; then echo "the host token is in the environment" >&2; exit 6; fi
if [ -d "$FORGE_SECRETS_DIR" ] && grep -rq "glpat-host" "$FORGE_SECRETS_DIR"; then echo "the host token is in a secret file" >&2; exit 7; fi
case "$FORGE_SESSION_KIND:$FORGE_STAGE" in
  stage:intake) echo '{"outputs":"Fix the flaky test.","next":"spec"}' > $r ;;
  stage:spec) echo '{"outputs":"SPEC"}' > $r ;;
  routing:spec) echo '{"next":"plan"}' > $r ;;
  stage:plan) echo '{"outputs":"1. Retry."}' > $r ;;
  stage:implement)
    branch=$(git -C repos/acme/tools symbolic-ref --short HEAD)
    echo "retry" > repos/acme/tools/retry.txt
    git -C repos/acme/tools add retry.txt
    git -C repos/acme/tools -c user.name=agent -c user.email=agent@example.test commit -q -m "Retry the fetch"
    printf '{"outputs":"on %s"}' "$branch" > $r ;;
  stage:audit) echo '{"outputs":"PASS"}' > $r ;;
  routing:audit) echo '{"next":"handoff"}' > $r ;;
  stage:handoff) echo '{"outputs":"Retry the fetch","pullRequest":{"title":"Retry the fetch","body":"It was flaky."}}' > $r ;;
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
        .env("HOST_TOKEN", HOST_TOKEN)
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

fn git_out(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").args(args).current_dir(dir).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn the_runner_pushes_the_branch_and_the_agent_only_commits() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    // acme/tools, which the factory does not list, as a bare repository.
    let src = root.join("src");
    std::fs::create_dir_all(&src).unwrap();
    git(&src, &["init", "-q"]);
    std::fs::write(src.join("README.md"), "tools\n").unwrap();
    git(&src, &["add", "."]);
    git(&src, &["commit", "-q", "-m", "first tool"]);
    let srv = root.join("srv/acme");
    std::fs::create_dir_all(&srv).unwrap();
    for name in ["tools", "widgets"] {
        git(
            root,
            &[
                "clone",
                "-q",
                "--bare",
                src.to_str().unwrap(),
                srv.join(format!("{name}.git")).to_str().unwrap(),
            ],
        );
    }

    let factory = root.join("factory");
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/spec-driven"),
        &factory,
    );
    let f = factory.join("factory.yaml");
    let text = std::fs::read_to_string(&f).unwrap();
    let text = text
        .replace("\n  runner: linux\n", "\n")
        .replacen(
            "x-forge:\n",
            "x-forge:\n  repositoryPolicy:\n    allow: [\"git.example.test/acme/*\"]\n",
            1,
        )
        .replace(
            "      prompt:\n        file: stages/handoff.md\n",
            "      prompt:\n        file: stages/handoff.md\n      x-forge:\n        openPullRequest: {}\n",
        );
    std::fs::write(&f, text).unwrap();
    let w = factory.join("workers/implementer/worker.md");
    let text = std::fs::read_to_string(&w).unwrap();
    std::fs::write(
        &w,
        text.replacen("secrets: [GITHUB_TOKEN]\n", "x-forge:\n  contribute: true\n", 1),
    )
    .unwrap();
    let script: PathBuf = root.join("fake-agent.sh");
    std::fs::write(&script, SCRIPT).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let s = serve(&factory, &root.join("forge.sqlite"), &script);

    // A `git` host: clone and push only, with a token Forge reads from its environment.
    let clone_url = format!("file://{}/srv/{{owner}}/{{name}}.git", root.display());
    let (code, out, err) = forge(
        &s,
        &[
            "code-host",
            "put",
            "git.example.test",
            "--kind",
            "git",
            "--clone-url",
            &clone_url,
            "--token-secret",
            "HOST_TOKEN",
        ],
        &[],
    );
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("git.example.test (git, token)"), "{out}");
    // github.com keeps no credential, but clones acme/widgets from the local copy.
    let (code, _, err) = forge(
        &s,
        &[
            "code-host",
            "put",
            "github.com",
            "--kind",
            "github",
            "--clone-url",
            &clone_url,
        ],
        &[],
    );
    assert_eq!(code, 0, "{err}");
    let (_, out, _) = forge(&s, &["code-host", "list"], &[]);
    assert!(out.contains("git.example.test") && out.contains("github.com"), "{out}");

    // A repository the policy does not allow is refused.
    let (code, _, err) = forge(
        &s,
        &["run", "start", "x", "--repo", "git.example.test/other/tools"],
        &[],
    );
    assert_ne!(code, 0);
    assert!(
        err.contains("run-repository") || err.contains("matches nothing"),
        "{err}"
    );

    let (code, out, err) = forge(
        &s,
        &[
            "run",
            "start",
            "Fix the flaky test",
            "--repo",
            "git.example.test/acme/tools",
            "--json",
        ],
        &[],
    );
    assert_eq!(code, 0, "{err}");
    let run: Value = serde_json::from_str(&out).unwrap();
    let id = run["id"].as_str().unwrap().to_string();
    let branch = format!("forge/{id}");

    let workdir = root.join("agent");
    let agent = || {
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
                ("FORGE_RUNNER_ALLOWED_EXECUTABLES", "/bin/sh"),
                // Both repositories clone from their code host's clone URL.
                ("FORGE_AGENT_REPO_URL", ""),
            ],
        )
    };
    for _ in 0..2 {
        let (code, _, err) = agent();
        assert_eq!(code, 0, "{err}");
        assert!(err.contains("accepted"), "{err}");
    }
    let (code, _, err) = forge(&s, &["run", "answer", &id, "freeze", "approved"], &[]);
    assert_eq!(code, 0, "{err}");
    for _ in 0..6 {
        let (code, _, err) = agent();
        assert_eq!(code, 0, "{err}");
        assert!(err.contains("accepted"), "{err}");
    }
    let (code, out, err) = forge(&s, &["run", "show", &id, "--json"], &[]);
    assert_eq!(code, 0, "{err}");
    let r: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(r["status"], "done", "{r:#}");
    let implement = r["visits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["stage"] == "implement")
        .unwrap();
    // The agent worked on the run's branch, which the runner checked out.
    assert_eq!(implement["outputs"], format!("on {branch}"));

    // The runner pushed the run's branch to acme/tools, and nothing else.
    let bare = root.join("srv/acme/tools.git");
    let refs = git_out(&bare, &["for-each-ref", "--format=%(refname)"]);
    let mut refs: Vec<&str> = refs.lines().collect();
    refs.sort();
    assert_eq!(refs, [format!("refs/heads/{branch}"), "refs/heads/main".to_string()]);
    assert_eq!(
        git_out(&bare, &["log", "-1", "--format=%s", &branch]),
        "Retry the fetch"
    );
    assert_eq!(git_out(&bare, &["log", "-1", "--format=%s", "main"]), "first tool");
    // widgets, on github.com where Forge has no credential, was cloned read-only.
    assert!(
        !r["contributions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["repository"]["name"] == "widgets")
    );

    // The contribution ends at the pushed branch: a `git` host has no pull requests.
    let c = r["contributions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["repository"]["name"] == "tools")
        .unwrap();
    assert_eq!(c["state"], "pushed", "{c:#}");
    assert_eq!(c["branch"], branch);
    assert_eq!(c["mode"], "direct");
    assert_eq!(
        c["headCommit"].as_str().unwrap(),
        git_out(&bare, &["rev-parse", &branch])
    );
    assert!(c["detail"].as_str().unwrap().contains("no pull request API"), "{c:#}");
    let (_, out, _) = forge(&s, &["run", "show", &id], &[]);
    assert!(
        out.contains(&format!(
            "contribution git.example.test/acme/tools: pushed on {branch} (direct)"
        )),
        "{out}"
    );

    // The token never reached a log.
    for sess in r["sessions"].as_array().unwrap() {
        let (_, out, _) = forge(&s, &["run", "log", sess["id"].as_str().unwrap()], &[]);
        assert!(!out.contains(HOST_TOKEN), "{out}");
    }
}
