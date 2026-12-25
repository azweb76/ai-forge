//! `forge serve` and `forge agent` on the host provider, on the machine's own operating system:
//! the runner advertises what it runs on, the server hands it a session whose runner file asks
//! for that OS, and the agent runs there. CI runs this on Linux, macOS and Windows, so the
//! macOS `setupCommands` (bash) and the Windows ones (PowerShell) run for real, not through the
//! stand-ins of `platforms.rs`.

use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const FORGE: &str = env!("CARGO_BIN_EXE_forge");

/// The OS name a runner file uses for this machine.
fn this_os() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    }
}

const SH_AGENT: &str = r#"#!/bin/sh
set -eu
cat > /dev/null
test "$FORGE_OS" = "$EXPECT_OS" || { echo "FORGE_OS is $FORGE_OS" >&2; exit 5; }
if [ "$EXPECT_OS" = macos ]; then
  grep -q mac-setup setup-ran.txt || { echo "the setup did not run" >&2; exit 6; }
fi
echo "agent ran on $FORGE_OS"
printf '{"outputs":"ok on %s"}' "$FORGE_OS" > "$FORGE_RESULT"
"#;

const PS_AGENT: &str = r#"$ErrorActionPreference = 'Stop'
$null = [Console]::In.ReadToEnd()
if ($env:FORGE_OS -ne 'windows') { [Console]::Error.WriteLine("FORGE_OS is $env:FORGE_OS"); exit 5 }
if (-not (Select-String -Quiet -Path 'setup-ran.txt' -Pattern 'win-setup')) {
  [Console]::Error.WriteLine('the setup did not run'); exit 6
}
Write-Output "agent ran on $env:FORGE_OS"
Set-Content -NoNewline -Path $env:FORGE_RESULT -Value ('{"outputs":"ok on ' + $env:FORGE_OS + '"}')
"#;

struct Server {
    child: Child,
    api: String,
    token: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn serve(factory: &Path, db: &Path, executor: &[String]) -> Server {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let executors = serde_json::json!({ "default": executor });
    let mut child = Command::new(FORGE)
        .arg("serve")
        .env("FORGE_LOCAL_RUNNERS", "off")
        .env("FORGE_LISTEN", format!("127.0.0.1:{port}"))
        .env("FORGE_FACTORY", factory)
        .env("FORGE_DB", db)
        .env("FORGE_EXECUTORS", executors.to_string())
        .env_remove("FORGE_API")
        .env_remove("FORGE_OIDC_KEY")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
    let mut token = None;
    let mut seen = Vec::new();
    while let Some(Ok(line)) = lines.next() {
        if line.starts_with("forge_op_") {
            token = Some(line.trim().to_string());
        }
        if line.contains("listening on") {
            break;
        }
        seen.push(line);
    }
    std::thread::spawn(move || for _ in lines {});
    let deadline = Instant::now() + Duration::from_secs(20);
    while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(Instant::now() < deadline, "forge serve did not come up: {seen:#?}");
        std::thread::sleep(Duration::from_millis(50));
    }
    Server {
        child,
        api: format!("http://127.0.0.1:{port}"),
        token: token.unwrap_or_else(|| panic!("no operator token: {seen:#?}")),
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

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

#[test]
fn a_host_runner_runs_a_session_for_its_own_os() {
    let os = this_os();
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let factory = root.join("factory");
    write(
        &factory,
        "factory.yaml",
        "schemaVersion: \"0.2.0\"\nname: Native\nrepositories: []\nworkerDefaults:\n  model: default-model\n  runner: native\n",
    );
    write(
        &factory,
        "workers/foreman/worker.md",
        "---\nworkerRole: foreman\n---\nYou finish requests.\n",
    );
    // A Linux runner file names an image; the host provider runs on the machine itself.
    let linux = if os == "linux" {
        "  linux:\n    dockerImage: debian:bookworm-slim\n"
    } else {
        ""
    };
    let setup = match os {
        "windows" => "Set-Content -Path setup-ran.txt -Value win-setup",
        _ => "echo mac-setup > setup-ran.txt",
    };
    write(
        &factory,
        "runners/native.yaml",
        &format!("platform:\n  os: {os}\n{linux}setupCommands:\n  - {setup}\n"),
    );
    let (executor, allowed) = if os == "windows" {
        let script = root.join("agent.ps1");
        std::fs::write(&script, PS_AGENT).unwrap();
        let argv = vec![
            "pwsh".to_string(),
            "-NoProfile".into(),
            "-NonInteractive".into(),
            "-File".into(),
            script.to_str().unwrap().to_string(),
        ];
        (argv, "pwsh")
    } else {
        let script = root.join("agent.sh");
        std::fs::write(&script, SH_AGENT).unwrap();
        (
            vec!["/bin/sh".to_string(), script.to_str().unwrap().to_string()],
            "/bin/sh",
        )
    };
    let s = serve(&factory, &root.join("forge.sqlite"), &executor);

    let (code, out, err) = forge(&s, &["validate"], &[]);
    assert_eq!(code, 0, "{out}{err}");
    let (code, token, err) = forge(&s, &["runner", "token", "native", "--provider", "host"], &[]);
    assert_eq!(code, 0, "{err}");
    let (code, out, err) = forge(&s, &["run", "start", "Say where you ran", "--json"], &[]);
    assert_eq!(code, 0, "{err}");
    let run: Value = serde_json::from_str(&out).unwrap();
    let id = run["id"].as_str().unwrap().to_string();

    // No --os: the runner advertises the machine it is on.
    let workdir = root.join("agent");
    let (code, out, err) = forge(
        &s,
        &[
            "agent",
            "--once",
            "--machine",
            "ci",
            "--name",
            "native",
            "--workdir",
            workdir.to_str().unwrap(),
        ],
        &[
            ("FORGE_RUNNER_TOKEN", token.trim()),
            ("FORGE_RUNNER_ALLOWED_EXECUTABLES", allowed),
            ("EXPECT_OS", os),
        ],
    );
    assert_eq!(code, 0, "{out}{err}");

    let (code, out, err) = forge(&s, &["run", "show", &id, "--json"], &[]);
    assert_eq!(code, 0, "{err}");
    let r: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(r["status"], "done", "{err}\n{r:#}");
    assert_eq!(r["visits"][0]["outputs"], format!("ok on {os}"), "{r:#}");
    let session = r["sessions"][0]["id"].as_str().unwrap();
    let (_, log, _) = forge(&s, &["run", "log", session], &[]);
    assert!(log.contains(&format!("agent ran on {os}")), "{log}");
}
