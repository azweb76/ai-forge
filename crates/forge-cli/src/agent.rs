//! `forge agent`: the host runner. It registers this machine, claims sessions for its runner
//! names, and runs each one as a child process in a fresh workspace.
//!
//! For each session the agent:
//! 1. makes `<workdir>/sessions/<session>-<attempt>` and clones the run's repositories under
//!    `repos/<owner>/<name>`;
//! 2. writes `.forge/packet.json`, `.forge/prompt.md`, and each secret to
//!    `.forge/secrets/<NAME>` (mode 0600);
//! 3. refuses an `argv[0]` that `FORGE_RUNNER_ALLOWED_EXECUTABLES` does not list;
//! 4. runs `argv` with no shell, in the workspace, with the prompt on stdin, and streams its
//!    output to the session log while it heartbeats the lease;
//! 5. reads `.forge/result.json`, submits it with the exit code, and removes the workspace.
//!
//! The child does not get the runner or operator token. Secrets reach it as files, named by
//! `FORGE_SECRETS_DIR`, never as environment variables. The child also gets `FORGE_SESSION_ID`,
//! `FORGE_RUN_ID`, `FORGE_STAGE`, `FORGE_SESSION_KIND` (`stage` or `routing`), `FORGE_PACKET`,
//! `FORGE_PROMPT` and `FORGE_RESULT`.

use crate::client::{self, types};
use anyhow::{Context, bail};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

pub const ALLOWED_ENV: &str = "FORGE_RUNNER_ALLOWED_EXECUTABLES";
pub const REPO_URL_ENV: &str = "FORGE_AGENT_REPO_URL";
const DEFAULT_REPO_URL: &str = "https://{host}/{owner}/{name}.git";
const CHUNK_BYTES: usize = 32 * 1024;

#[derive(clap::Args)]
pub struct AgentArgs {
    /// Base URL of `forge serve`.
    #[arg(long, env = "FORGE_API", default_value = "http://127.0.0.1:8740")]
    pub api: String,
    /// The runner token `forge serve` printed for the `host` runner.
    #[arg(long, env = "FORGE_RUNNER_TOKEN", hide_env_values = true)]
    pub token: Option<String>,
    /// This machine's name in listRunners. Defaults to $HOSTNAME.
    #[arg(long)]
    pub machine: Option<String>,
    /// Runner names this machine serves. `host` also serves stages with no runner.
    #[arg(long = "name", default_value = "host")]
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
}

/// Programs the agent may start, from `FORGE_RUNNER_ALLOWED_EXECUTABLES` (comma-separated).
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
             forge agent starts nothing else"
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
fn inside(root: &Path, rel: &str) -> anyhow::Result<PathBuf> {
    let p = Path::new(rel);
    if p.is_absolute() || p.components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
        bail!("the path `{rel}` is not a plain relative path");
    }
    Ok(root.join(p))
}

fn secret_name_ok(n: &str) -> bool {
    !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

struct Agent {
    client: client::Client,
    api: String,
    allowed: Vec<String>,
    repo_template: String,
    workdir: PathBuf,
    keep: bool,
}

fn http(api: &str, token: &str) -> anyhow::Result<client::Client> {
    let mut headers = reqwest::header::HeaderMap::new();
    let mut v = reqwest::header::HeaderValue::from_str(&format!("Bearer {}", token.trim()))
        .context("FORGE_RUNNER_TOKEN is not a valid header value")?;
    v.set_sensitive(true);
    headers.insert(reqwest::header::AUTHORIZATION, v);
    let http = reqwest::Client::builder()
        .default_headers(headers)
        .user_agent(concat!("forge-agent/", env!("CARGO_PKG_VERSION")))
        .build()?;
    Ok(client::Client::new_with_client(api.trim_end_matches('/'), http))
}

/// The status of an API error, if it was an error response.
fn status<T>(r: &Result<T, client::Error<client::ByteStream>>) -> Option<u16> {
    match r {
        Err(client::Error::ErrorResponse(rv)) => Some(rv.status().as_u16()),
        Err(client::Error::UnexpectedResponse(rv)) => Some(rv.status().as_u16()),
        _ => None,
    }
}

fn describe(api: &str, e: client::Error<client::ByteStream>) -> anyhow::Error {
    match e {
        client::Error::ErrorResponse(rv) => {
            let s = rv.status();
            let hint = match s.as_u16() {
                401 => "; FORGE_RUNNER_TOKEN is not an active runner token",
                403 => "; the token is not bound to every --name",
                421 => "; FORGE_API must be the URL the server was started with",
                _ => "",
            };
            anyhow::anyhow!("{api} answered {s}{hint}")
        }
        client::Error::CommunicationError(e) => {
            anyhow::anyhow!("could not reach {api}: {e}. Is `forge serve` running?")
        }
        e => anyhow::anyhow!("{api}: {e}"),
    }
}

/// Builds a generated request type from JSON, which takes care of its constrained strings.
fn body<T: serde::de::DeserializeOwned>(v: Value) -> anyhow::Result<T> {
    serde_json::from_value(v).context("build the request")
}

pub async fn run(args: AgentArgs) -> anyhow::Result<std::process::ExitCode> {
    let token = args
        .token
        .as_deref()
        .filter(|t| !t.trim().is_empty())
        .context("set FORGE_RUNNER_TOKEN to the runner token `forge serve` printed")?;
    let allowed = allowed_executables(std::env::var(ALLOWED_ENV).ok().as_deref())?;
    let machine = args
        .machine
        .clone()
        .or_else(|| std::env::var("HOSTNAME").ok())
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(|| "host".to_string());
    std::fs::create_dir_all(args.workdir.join("sessions"))
        .with_context(|| format!("create {}", args.workdir.display()))?;
    let agent = Agent {
        client: http(&args.api, token)?,
        api: args.api.clone(),
        allowed,
        repo_template: std::env::var(REPO_URL_ENV)
            .ok()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_REPO_URL.to_string()),
        workdir: std::fs::canonicalize(&args.workdir)?,
        keep: args.keep_workspaces,
    };
    let reg = agent
        .client
        .register_runner(&body(
            json!({ "machine": machine, "names": args.names, "provider": "host" }),
        )?)
        .await
        .map_err(|e| describe(&agent.api, e))?
        .into_inner();
    eprintln!(
        "forge agent: {} registered as {} for [{}]; lease {}s; running {}",
        reg.machine,
        reg.machine_id,
        reg.names.join(", "),
        reg.lease_seconds,
        agent.allowed.join(", ")
    );
    let lease = Duration::from_secs(reg.lease_seconds.max(3) as u64);
    let claim: types::ClaimRequest = body(json!({ "machineId": reg.machine_id }))?;
    loop {
        let got = tokio::select! {
            r = agent.client.claim_session(&claim) => r.map_err(|e| describe(&agent.api, e))?.into_inner(),
            _ = tokio::signal::ctrl_c() => return Ok(std::process::ExitCode::SUCCESS),
        };
        match got.session {
            Some(s) if got.claimed => {
                if let Err(e) = agent.session(s, lease).await {
                    eprintln!("forge agent: {e:#}");
                }
                if args.once {
                    return Ok(std::process::ExitCode::SUCCESS);
                }
            }
            _ if args.once => {
                eprintln!("forge agent: no session is ready");
                return Ok(std::process::ExitCode::SUCCESS);
            }
            _ => {
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(args.poll_seconds.max(1))) => {}
                    _ = tokio::signal::ctrl_c() => return Ok(std::process::ExitCode::SUCCESS),
                }
            }
        }
    }
}

/// What came of running the child.
struct Outcome {
    exit_code: i32,
    error: Option<String>,
    /// The lease was lost (stale, or the run was cancelled); nothing is submitted.
    lost: bool,
}

impl Agent {
    async fn session(&self, s: types::ClaimedSession, lease: Duration) -> anyhow::Result<()> {
        let ws = self
            .workdir
            .join("sessions")
            .join(format!("{}-{}", s.session_id, s.attempt));
        eprintln!(
            "forge agent: {} session {} on `{}` (run {}, attempt {})",
            serde_json::to_value(s.kind)?.as_str().unwrap_or("?"),
            s.session_id,
            s.stage,
            s.run_id,
            s.attempt
        );
        let outcome = match self.prepare(&s, &ws).await {
            Ok(()) => self.execute(&s, &ws, lease).await,
            Err(e) => Outcome {
                exit_code: 127,
                error: Some(format!("{e:#}")),
                lost: false,
            },
        };
        let result = if outcome.lost {
            None
        } else {
            Some(self.submit(&s, &ws, outcome).await)
        };
        if !self.keep {
            let _ = std::fs::remove_dir_all(&ws);
        }
        match result {
            None => eprintln!(
                "forge agent: the lease on {} was lost; nothing was submitted",
                s.session_id
            ),
            Some(Ok(a)) => eprintln!(
                "forge agent: {} {}{}; run {}",
                s.session_id,
                serde_json::to_value(a.outcome)?.as_str().unwrap_or("?"),
                a.detail.map(|d| format!(" ({d})")).unwrap_or_default(),
                serde_json::to_value(a.run_status)?.as_str().unwrap_or("?"),
            ),
            Some(Err(e)) => return Err(e),
        }
        Ok(())
    }

    async fn prepare(&self, s: &types::ClaimedSession, ws: &Path) -> anyhow::Result<()> {
        let program = s.argv.first().context("the session has an empty argv")?;
        if !self.allowed.iter().any(|a| a == program) {
            bail!("`{program}` is not in {ALLOWED_ENV}; the agent did not start it");
        }
        if !s.missing_secrets.is_empty() {
            bail!("the server's environment does not set {}", s.missing_secrets.join(", "));
        }
        let forge = ws.join(".forge");
        std::fs::create_dir_all(forge.join("secrets"))?;
        for r in &s.repositories {
            let dest = inside(ws, &r.path)?;
            std::fs::create_dir_all(dest.parent().unwrap())?;
            let url = repo_url(&self.repo_template, &r.code_forge, &r.owner, &r.name);
            let out = tokio::process::Command::new("git")
                .args(["clone", "--quiet", "--", &url])
                .arg(&dest)
                .env("GIT_TERMINAL_PROMPT", "0")
                .stdin(Stdio::null())
                .output()
                .await
                .context("run git")?;
            if !out.status.success() {
                bail!(
                    "git clone {}/{} failed: {}",
                    r.owner,
                    r.name,
                    String::from_utf8_lossy(&out.stderr).trim()
                );
            }
        }
        std::fs::write(forge.join("packet.json"), serde_json::to_vec_pretty(&s.packet)?)?;
        std::fs::write(forge.join("prompt.md"), &s.prompt)?;
        for (name, value) in &s.secrets {
            if !secret_name_ok(name) {
                bail!("the secret name `{name}` is not a plain name");
            }
            let path = forge.join("secrets").join(name);
            std::fs::write(&path, value)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
            }
        }
        let _ = std::fs::remove_file(forge.join("result.json"));
        Ok(())
    }

    async fn execute(&self, s: &types::ClaimedSession, ws: &Path, lease: Duration) -> Outcome {
        let mut cmd = tokio::process::Command::new(&s.argv[0]);
        cmd.args(&s.argv[1..])
            .current_dir(ws)
            .env_remove("FORGE_RUNNER_TOKEN")
            .env_remove("FORGE_TOKEN")
            .env_remove(ALLOWED_ENV)
            .env("FORGE_SESSION_ID", &s.session_id)
            .env("FORGE_RUN_ID", &s.run_id)
            .env("FORGE_STAGE", &s.stage)
            .env(
                "FORGE_SESSION_KIND",
                serde_json::to_value(s.kind)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_string))
                    .unwrap_or_default(),
            )
            .env("FORGE_PACKET", ".forge/packet.json")
            .env("FORGE_PROMPT", ".forge/prompt.md")
            .env("FORGE_RESULT", ".forge/result.json")
            .env("FORGE_SECRETS_DIR", ws.join(".forge/secrets"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                return Outcome {
                    exit_code: 127,
                    error: Some(format!("could not start `{}`: {e}", s.argv[0])),
                    lost: false,
                };
            }
        };
        if let Some(mut stdin) = child.stdin.take() {
            let prompt = s.prompt.clone();
            tokio::spawn(async move {
                let _ = stdin.write_all(prompt.as_bytes()).await;
                let _ = stdin.shutdown().await;
            });
        }

        // Output lines go to one sender that batches them into log chunks.
        let (tx, mut rx) = mpsc::channel::<String>(256);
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
            let tx = tx.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stream).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if tx.send(line).await.is_err() {
                        break;
                    }
                }
            });
        }
        drop(tx);
        let lost = Arc::new(AtomicBool::new(false));
        let client = self.client.clone();
        let sid = s.session_id.clone();
        let lease_id = s.lease_id.clone();
        let log_lost = lost.clone();
        let logger = tokio::spawn(async move {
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
                while !buf.is_empty() && !log_lost.load(Ordering::Relaxed) {
                    let mut end = buf.len().min(60_000);
                    while !buf.is_char_boundary(end) {
                        end -= 1;
                    }
                    let chunk: String = buf.drain(..end).collect();
                    let req = json!({ "leaseId": lease_id, "seq": seq, "chunk": chunk });
                    let Ok(req) = serde_json::from_value::<types::LogChunkRequest>(req) else {
                        break;
                    };
                    let r = client.append_session_log(&sid, &req).await;
                    if matches!(status(&r), Some(404 | 409)) {
                        log_lost.store(true, Ordering::Relaxed);
                    }
                    seq += 1;
                }
                buf.clear();
            }
        });

        let every = (lease / 3).max(Duration::from_secs(1));
        let hb: types::LeaseRequest = serde_json::from_value(json!({ "leaseId": s.lease_id })).unwrap();
        let mut tick = tokio::time::interval(every);
        tick.tick().await;
        let waited = loop {
            tokio::select! {
                st = child.wait() => break st,
                _ = tick.tick() => {
                    let r = self.client.heartbeat_session(&s.session_id, &hb).await;
                    if matches!(status(&r), Some(404 | 409)) || lost.load(Ordering::Relaxed) {
                        lost.store(true, Ordering::Relaxed);
                        let _ = child.kill().await;
                        break child.wait().await;
                    }
                }
            }
        };
        let _ = logger.await;
        let lost = lost.load(Ordering::Relaxed);
        match waited {
            Ok(st) => Outcome {
                exit_code: st.code().unwrap_or(-1),
                error: st
                    .code()
                    .is_none()
                    .then(|| "the process was killed by a signal".to_string()),
                lost,
            },
            Err(e) => Outcome {
                exit_code: -1,
                error: Some(format!("waiting for the process failed: {e}")),
                lost,
            },
        }
    }

    async fn submit(&self, s: &types::ClaimedSession, ws: &Path, o: Outcome) -> anyhow::Result<types::ResultAccepted> {
        let mut req = json!({ "leaseId": s.lease_id, "exitCode": o.exit_code });
        let mut error = o.error;
        match std::fs::read(ws.join(".forge/result.json")) {
            Ok(bytes) => match serde_json::from_slice::<Value>(&bytes)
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
        if let Some(e) = error {
            let mut e = e;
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
    fn allowlist_is_required() {
        assert!(allowed_executables(None).is_err());
        assert!(allowed_executables(Some(" , ")).is_err());
        assert_eq!(
            allowed_executables(Some("claude, /bin/sh")).unwrap(),
            ["claude", "/bin/sh"]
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
