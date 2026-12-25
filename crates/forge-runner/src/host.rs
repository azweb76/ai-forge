//! The `host` provider: runs the agent as a child process on this machine.
//!
//! It writes each secret to `.forge/secrets/<NAME>` (mode 0600), then runs `argv` with no shell,
//! in the workspace, with the prompt on stdin. The child does not get the runner or operator
//! token. Secrets reach it as files, named by `FORGE_SECRETS_DIR`, never as environment variables.
//!
//! Phase 8: on a machine that advertised macOS or Windows, the runner file's `setupCommands` run
//! first, in the workspace: one `bash -e` script on macOS, one PowerShell script on Windows that
//! stops at the first command that fails. A linux runner file's `setupCommands` stay for its
//! container; the host provider on Linux does not run them, as before. Cloud credentials are
//! secrets like any other, and `CLOUDSDK_AUTH_ACCESS_TOKEN_FILE` and `AWS_SHARED_CREDENTIALS_FILE`
//! name their files. `FORGE_OS` is the advertised OS, and `FORGE_COMPUTER_USE=1` is set when the
//! session asked for computer use on a machine that registered it.

use crate::client::types;
use crate::runner::{
    ALLOWED_ENV, Ctx, Lease, Log, Os, Outcome, exited, kind, model, run_logged, runner_name, working_directory,
};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

/// The PowerShell script for `setupCommands`: stop at the first error, and at the first native
/// command that exits non-zero.
pub fn powershell_script(commands: &[&str]) -> String {
    let mut out = String::from("$ErrorActionPreference = 'Stop'\n");
    for c in commands {
        out.push_str(c);
        out.push_str("\nif ($LASTEXITCODE) { exit $LASTEXITCODE }\n");
    }
    out
}

/// Runs the runner file's `setupCommands` on this machine, for macOS and Windows.
async fn setup(ctx: &Ctx, s: &types::ClaimedSession, ws: &Path, lease: &Lease, log: &Log) -> Option<Outcome> {
    if ctx.platform.os == Os::Linux {
        return None;
    }
    let commands: Vec<&str> = s
        .runner
        .as_ref()
        .and_then(|r| r.spec.get("setupCommands"))
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if commands.is_empty() {
        return None;
    }
    log.line(format!("forge runner: running {} setup command(s)", commands.len()))
        .await;
    let (mut cmd, stdin) = if ctx.platform.os == Os::Windows {
        let script = ws.join(".forge/setup.ps1");
        if let Err(e) = std::fs::write(&script, powershell_script(&commands)) {
            return Some(Outcome::failed(125, format!("could not write the setup script: {e}")));
        }
        let mut c = tokio::process::Command::new(&ctx.powershell);
        c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(&script);
        (c, None)
    } else {
        let mut c = tokio::process::Command::new("bash");
        c.args(["-e", "-s"]);
        (c, Some(format!("{}\n", commands.join("\n")).into_bytes()))
    };
    cmd.current_dir(ws)
        .env_remove("FORGE_RUNNER_TOKEN")
        .env_remove("FORGE_TOKEN")
        .env_remove(ALLOWED_ENV)
        .env("FORGE_WORKSPACE", ws)
        .env("FORGE_OS", ctx.platform.os.as_str())
        .env("FORGE_SECRETS_DIR", ws.join(".forge/secrets"));
    match run_logged(cmd, stdin, log, lease.lost.clone()).await {
        Ok(None) => Some(Outcome::lost()),
        Ok(Some(st)) if st.success() => None,
        Ok(Some(st)) => Some(Outcome::failed(
            st.code().unwrap_or(-1),
            format!("setupCommands failed with exit code {}", st.code().unwrap_or(-1)),
        )),
        Err(e) => Some(Outcome::failed(125, format!("could not run setupCommands: {e}"))),
    }
}

fn write_secrets(s: &types::ClaimedSession, ws: &Path) -> std::io::Result<()> {
    let dir = ws.join(".forge/secrets");
    std::fs::create_dir_all(&dir)?;
    for (name, value) in &s.secrets {
        let path = dir.join(name);
        std::fs::write(&path, value)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        }
    }
    Ok(())
}

pub async fn execute(ctx: &Ctx, s: &types::ClaimedSession, ws: &Path, lease: &Lease, log: &Log) -> Outcome {
    if let Err(e) = write_secrets(s, ws) {
        return Outcome::failed(127, format!("could not write the secrets: {e}"));
    }
    if let Some(o) = setup(ctx, s, ws, lease, log).await {
        return o;
    }
    let cwd = match working_directory(ws, s) {
        Ok(cwd) => cwd,
        Err(e) => return Outcome::failed(127, format!("{e:#}")),
    };
    let metadata_path = |relative| {
        if cwd == ws {
            PathBuf::from(relative)
        } else {
            ws.join(relative)
        }
    };
    let mut cmd = tokio::process::Command::new(&s.argv[0]);
    cmd.args(crate::claude::executor_args(&s.packet.executor, &s.argv, ws))
        .current_dir(&cwd)
        .env_remove("FORGE_RUNNER_TOKEN")
        .env_remove("FORGE_TOKEN")
        .env_remove(ALLOWED_ENV)
        .env("FORGE_SESSION_ID", &s.session_id)
        .env("FORGE_RUN_ID", &s.run_id)
        .env("FORGE_FACTORY_ID", &s.factory)
        .env("FORGE_STAGE", &s.stage)
        .env("FORGE_SESSION_KIND", kind(s))
        .env("FORGE_WORKER", &s.packet.worker)
        .env("FORGE_MODEL", model(&s.packet))
        .env("FORGE_RUNNER", runner_name(s))
        .env("FORGE_WORKSPACE", ws)
        .env("FORGE_PACKET", metadata_path(".forge/packet.json"))
        .env("FORGE_PROMPT", metadata_path(".forge/prompt.md"))
        .env("FORGE_RESULT", metadata_path(".forge/result.json"))
        .env("FORGE_SECRETS_DIR", ws.join(".forge/secrets"))
        .env("FORGE_OS", ctx.platform.os.as_str());
    if s.capabilities.as_ref().and_then(|c| c.computer_use).unwrap_or(false) {
        cmd.env("FORGE_COMPUTER_USE", "1");
    }
    let names: Vec<&str> = s.secrets.keys().map(String::as_str).collect();
    let dir = ws.join(".forge/secrets");
    for (k, v) in crate::cloud::env(&names, |n| dir.join(n).display().to_string()) {
        cmd.env(k, v);
    }
    let placement = s
        .packet
        .instructions
        .working_directory
        .as_ref()
        .map(|relative| Map::from_iter([("workingDirectory".into(), json!(relative))]));
    if !lease.running(placement).await {
        return Outcome::lost();
    }
    match run_logged(cmd, Some(s.prompt.clone().into_bytes()), log, lease.lost.clone()).await {
        Ok(st) => exited(st, "the process"),
        Err(e) => Outcome::failed(127, format!("could not start `{}`: {e}", s.argv[0])),
    }
}
