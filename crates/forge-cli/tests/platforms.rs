//! Phase 8 end to end: `forge agent` on the host provider advertising macOS, Windows and computer
//! use, and cloud credentials from the server's OIDC tokens through a fake STS.
//!
//! The machine is Linux in CI, so "macOS" and "Windows" here are what the runner advertises:
//! the server hands it those sessions, the runner checks them against what it advertised, runs
//! macOS `setupCommands` with bash and Windows ones with the PowerShell it is given (a stand-in
//! script here), and runs the agent. The checks that need a real Mac or Windows machine are the
//! ones the stand-ins replace.
#![cfg(unix)]

use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const FORGE: &str = env!("CARGO_BIN_EXE_forge");
const GCP_ACCESS: &str = "ya29.fake-sa-token-0123456789";
const AWS_SECRET: &str = "fakeSecretAccessKey0123456789";
/// AWS session tokens issued by the fake STS, so each exchange gets a new one.
static ISSUED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

const AGENT: &str = r#"#!/bin/sh
set -eu
cat > /dev/null
case "$FORGE_RUNNER" in
  mac) grep -q mac-setup setup-ran.txt; test "$FORGE_OS" = macos ;;
  win)
    grep -q 'Write-Output win-setup' ps-setup.txt
    grep -q 'ErrorActionPreference' ps-setup.txt
    test "$FORGE_OS" = windows ;;
  desk)
    test "${FORGE_COMPUTER_USE:-}" = 1
    # The runner renews the cloud credentials while the session runs.
    first=$(cat "$FORGE_SECRETS_DIR/FORGE_AWS_CREDENTIALS")
    i=0
    while [ "$(cat "$FORGE_SECRETS_DIR/FORGE_AWS_CREDENTIALS")" = "$first" ]; do
      i=$((i + 1)); [ $i -lt 100 ] || { echo "the AWS credentials were not renewed" >&2; exit 7; }
      sleep 0.1
    done
    echo "renewed $(sh -c 'cat "$FORGE_SECRETS_DIR/FORGE_AWS_CREDENTIALS"' | grep -c SessionToken)" ;;
  *) echo "unexpected runner $FORGE_RUNNER" >&2; exit 5 ;;
esac
# Cloud credentials arrive as files; the OIDC token does not.
echo "gcp token $(cat "$CLOUDSDK_AUTH_ACCESS_TOKEN_FILE")"
grep -q "credential_process" "$AWS_CONFIG_FILE"
test "$AWS_SHARED_CREDENTIALS_FILE" = "$AWS_CONFIG_FILE"
sh -c 'cat "$FORGE_SECRETS_DIR/FORGE_AWS_CREDENTIALS"' | grep -q '"SecretAccessKey"' 
if grep -rq "eyJ" .forge/packet.json "$FORGE_SECRETS_DIR"; then echo "an OIDC token reached the agent" >&2; exit 6; fi
printf '{"outputs":"ok on %s, secret %s"}' "$FORGE_RUNNER" "$(cat "$CLOUDSDK_AUTH_ACCESS_TOKEN_FILE")" > .forge/result.json
"#;

/// Stands in for pwsh: keeps the script it was given, then succeeds.
const PWSH: &str = r#"#!/bin/sh
for a in "$@"; do last="$a"; done
cp "$last" ps-setup.txt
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

fn serve(factory: &Path, db: &Path, script: &Path) -> Server {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let executors = serde_json::json!({ "default": ["/bin/sh", script.to_str().unwrap()] });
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
    while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(Instant::now() < deadline, "forge serve did not come up");
        std::thread::sleep(Duration::from_millis(50));
    }
    Server {
        child,
        api: format!("http://127.0.0.1:{port}"),
        token: token.expect("an operator token"),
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

/// A fake GCP STS, IAM credentials and AWS STS on one port. It keeps every subject token it was
/// sent, so the test can look for them where they must not be.
fn fake_clouds() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let keep = seen.clone();
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let Ok(mut conn) = conn else { continue };
            let mut reader = BufReader::new(conn.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let mut len = 0usize;
            let mut auth = String::new();
            loop {
                let mut h = String::new();
                reader.read_line(&mut h).unwrap();
                let h = h.trim_end();
                if h.is_empty() {
                    break;
                }
                let lower = h.to_ascii_lowercase();
                if let Some(v) = lower.strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap();
                }
                if lower.starts_with("authorization:") {
                    auth = h["authorization:".len()..].trim().to_string();
                }
            }
            let mut body = vec![0; len];
            reader.read_exact(&mut body).unwrap();
            let body = String::from_utf8_lossy(&body).into_owned();
            let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
            let (status, ctype, answer) = if path == "/v1/token" {
                let v: Value = serde_json::from_str(&body).unwrap();
                let ok = v["audience"]
                    .as_str()
                    .is_some_and(|a| a.ends_with("/workloadIdentityPools/forge-pool/providers/forge"));
                keep.lock()
                    .unwrap()
                    .push(v["subjectToken"].as_str().unwrap_or("").to_string());
                if ok {
                    (
                        "200 OK",
                        "application/json",
                        r#"{"access_token":"federated-0123456789","token_type":"Bearer","expires_in":3600}"#
                            .to_string(),
                    )
                } else {
                    (
                        "400 Bad Request",
                        "application/json",
                        r#"{"error":"invalid_target"}"#.to_string(),
                    )
                }
            } else if path
                .starts_with("/v1/projects/-/serviceAccounts/agent@acme.iam.gserviceaccount.com:generateAccessToken")
            {
                if auth == "Bearer federated-0123456789" {
                    (
                        "200 OK",
                        "application/json",
                        format!(r#"{{"accessToken":"{GCP_ACCESS}","expireTime":"2030-01-01T00:00:00Z"}}"#),
                    )
                } else {
                    ("401 Unauthorized", "application/json", "{}".to_string())
                }
            } else if path.starts_with("/?") && path.contains("Action=AssumeRoleWithWebIdentity") {
                let token = path
                    .split('&')
                    .find_map(|kv| kv.strip_prefix("WebIdentityToken="))
                    .unwrap_or("")
                    .to_string();
                keep.lock().unwrap().push(token);
                let n = ISSUED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                (
                    "200 OK",
                    "text/xml",
                    format!(
                        "<AssumeRoleWithWebIdentityResponse><AssumeRoleWithWebIdentityResult><Credentials>\
                         <AccessKeyId>ASIAFAKEKEY0123</AccessKeyId><SecretAccessKey>{AWS_SECRET}</SecretAccessKey>\
                         <SessionToken>FwoGZXIvYXdzEFAKESESSION{n:04}</SessionToken><Expiration>2030-01-01T00:00:00Z</Expiration>\
                         </Credentials></AssumeRoleWithWebIdentityResult></AssumeRoleWithWebIdentityResponse>"
                    ),
                )
            } else {
                ("404 Not Found", "text/plain", "no".to_string())
            };
            let _ = write!(
                conn,
                "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    (url, seen)
}

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

fn use_runner(factory: &Path, runner: &str) {
    write(
        factory,
        "factory.yaml",
        &format!(
            "schemaVersion: \"0.2.0\"
name: Platforms
repositories: []
workerDefaults:
  model: default-model
  runner: {runner}
cloudProviders:
  gcp:
    projectNumber: \"123456\"
    workloadIdentityFederationPoolId: forge-pool
    workloadIdentityFederationProviderId: forge
    serviceAccountEmail: agent@acme.iam.gserviceaccount.com
  aws:
    roleArn: arn:aws:iam::111122223333:role/forge-agent
"
        ),
    );
}

#[test]
fn macos_windows_and_computer_use_sessions_run_on_runners_that_advertised_them() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let factory = root.join("factory");
    use_runner(&factory, "mac");
    write(
        &factory,
        "workers/foreman/worker.md",
        "---\nworkerRole: foreman\n---\nYou finish requests.\n",
    );
    write(
        &factory,
        "runners/mac.yaml",
        "platform:\n  os: macos\n  mac:\n    version: \"15\"\nsetupCommands:\n  - echo mac-setup > setup-ran.txt\n",
    );
    write(
        &factory,
        "runners/win.yaml",
        "platform:\n  os: windows\nsetupCommands:\n  - Write-Output win-setup\n",
    );
    write(
        &factory,
        "runners/desk.yaml",
        "platform:\n  os: macos\ncapabilities:\n  computerUse: true\n",
    );
    let script = root.join("agent.sh");
    std::fs::write(&script, AGENT).unwrap();
    let pwsh = root.join("fake-pwsh");
    std::fs::write(&pwsh, PWSH).unwrap();
    std::fs::set_permissions(&pwsh, std::fs::Permissions::from_mode(0o755)).unwrap();
    let db = root.join("forge.sqlite");
    let s = serve(&factory, &db, &script);
    let (clouds, seen) = fake_clouds();

    let (code, out, err) = forge(&s, &["validate"], &[]);
    assert_eq!(code, 0, "{out}{err}");
    let token = |name: &str| {
        let (code, out, err) = forge(&s, &["runner", "token", name, "--provider", "host"], &[]);
        assert_eq!(code, 0, "{err}");
        out.trim().to_string()
    };
    let workdir = root.join("agent");
    let pwsh_path = pwsh.to_str().unwrap().to_string();
    let agent = |token: &str, name: &str, extra: &[&str]| {
        let mut args = vec![
            "agent",
            "--once",
            "--machine",
            "ci",
            "--name",
            name,
            "--workdir",
            workdir.to_str().unwrap(),
            "--powershell",
            pwsh_path.as_str(),
        ];
        args.extend_from_slice(extra);
        forge(
            &s,
            &args,
            &[
                ("FORGE_RUNNER_TOKEN", token),
                ("FORGE_RUNNER_ALLOWED_EXECUTABLES", "/bin/sh"),
                ("FORGE_RUNNER_GCP_STS_URL", clouds.as_str()),
                ("FORGE_RUNNER_GCP_IAM_URL", clouds.as_str()),
                ("FORGE_RUNNER_AWS_STS_URL", clouds.as_str()),
                ("FORGE_RUNNER_CLOUD_REFRESH_SECONDS", "1"),
            ],
        )
    };
    let start = |intent: &str| {
        let (code, out, err) = forge(&s, &["run", "start", intent, "--json"], &[]);
        assert_eq!(code, 0, "{err}");
        let run: Value = serde_json::from_str(&out).unwrap();
        run["id"].as_str().unwrap().to_string()
    };

    // macOS: the server does not hand the session to a runner that registered linux, and no
    // attempt is used.
    let mac = token("mac");
    let run_mac = start("Build the Mac app");
    let (code, _, err) = agent(&mac, "mac", &["--os", "linux"]);
    assert_eq!(code, 3, "{err}");
    assert!(err.contains("registered linux"), "{err}");
    let r = show(&s, &run_mac);
    assert_eq!(r["visits"][0]["attempts"], 0, "{r:#}");
    assert!(
        r["sessions"][0]["error"].as_str().unwrap().contains("registered linux"),
        "{r:#}"
    );
    // One that advertised macOS 15.2 runs the setup and the agent.
    let (code, _, err) = agent(&mac, "mac", &["--os", "macos", "--mac-version", "15.2"]);
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("accepted"), "{err}");
    let r = show(&s, &run_mac);
    assert_eq!(r["status"], "done", "{r:#}");
    let outputs = r["visits"][0]["outputs"].as_str().unwrap().to_string();
    assert!(outputs.starts_with("ok on mac"), "{outputs}");
    // The agent printed its GCP token into the result and the log; neither keeps it.
    assert!(outputs.contains("[secret:FORGE_GCP_ACCESS_TOKEN]"), "{outputs}");
    let session = r["sessions"][0]["id"].as_str().unwrap();
    let (_, log, _) = forge(&s, &["run", "log", session], &[]);
    assert!(log.contains("gcp token [secret:FORGE_GCP_ACCESS_TOKEN]"), "{log}");

    // Windows: setupCommands go to PowerShell.
    use_runner(&factory, "win");
    let win = token("win");
    let run_win = start("Build the Windows app");
    let (code, _, err) = agent(&win, "win", &["--os", "windows"]);
    assert_eq!(code, 0, "{err}");
    let r = show(&s, &run_win);
    assert_eq!(r["status"], "done", "{err}\n{r:#}");

    // Computer use: refused by a runner that did not register it, run by one that did.
    use_runner(&factory, "desk");
    let desk = token("desk");
    let run_desk = start("Click through the app");
    let (_, _, err) = agent(&desk, "desk", &["--os", "macos"]);
    assert!(err.contains("computerUse"), "{err}");
    let (_, _, err) = agent(&desk, "desk", &["--os", "macos", "--computer-use"]);
    let r = show(&s, &run_desk);
    assert_eq!(r["status"], "done", "{err}\n{r:#}");
    assert_eq!(r["visits"][0]["attempts"], 0, "the refusal used no attempt: {r:#}");
    let session = r["sessions"][0]["id"].as_str().unwrap();
    let (_, log, _) = forge(&s, &["run", "log", session], &[]);
    assert!(log.contains("renewed the cloud credentials"), "{log}");
    assert!(!log.contains("FwoGZXIvYXdzEFAKESESSION"), "{log}");

    // The runners exchanged a token for each provider on each successful claim, and no token
    // or credential is in SQLite or the run views.
    let tokens = seen.lock().unwrap().clone();
    assert!(tokens.len() >= 6, "{tokens:?}");
    assert!(tokens.iter().all(|t| t.starts_with("eyJ")), "{tokens:?}");
    let mut stored = Vec::new();
    for ext in ["", "-wal"] {
        let p = format!("{}{ext}", db.display());
        if let Ok(b) = std::fs::read(&p) {
            stored.extend(b);
        }
    }
    let stored = String::from_utf8_lossy(&stored);
    for secret in tokens
        .iter()
        .map(String::as_str)
        .chain([GCP_ACCESS, AWS_SECRET, "federated-0123456789"])
    {
        assert!(!stored.contains(secret), "SQLite holds {secret}");
        for run in [&run_mac, &run_win, &run_desk] {
            assert!(!show(&s, run).to_string().contains(secret));
        }
    }
    // The signing key lives beside the database, readable by its owner only.
    let key = root.join("forge.sqlite.oidc-key");
    let mode = std::fs::metadata(&key).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}
