//! The `host` provider: runs the agent as a child process on this machine.
//!
//! It writes each secret to `.forge/secrets/<NAME>` (mode 0600), then runs `argv` with no shell,
//! in the workspace, with the prompt on stdin. The child does not get the runner or operator
//! token. Secrets reach it as files, named by `FORGE_SECRETS_DIR`, never as environment variables.

use crate::client::types;
use crate::runner::{ALLOWED_ENV, Ctx, Lease, Log, Outcome, exited, kind, model, run_logged, runner_name};
use std::path::Path;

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

pub async fn execute(_ctx: &Ctx, s: &types::ClaimedSession, ws: &Path, lease: &Lease, log: &Log) -> Outcome {
    if let Err(e) = write_secrets(s, ws) {
        return Outcome::failed(127, format!("could not write the secrets: {e}"));
    }
    let mut cmd = tokio::process::Command::new(&s.argv[0]);
    cmd.args(&s.argv[1..])
        .current_dir(ws)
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
        .env("FORGE_PACKET", ".forge/packet.json")
        .env("FORGE_PROMPT", ".forge/prompt.md")
        .env("FORGE_RESULT", ".forge/result.json")
        .env("FORGE_SECRETS_DIR", ws.join(".forge/secrets"));
    if !lease.running(None).await {
        return Outcome::lost();
    }
    match run_logged(cmd, Some(s.prompt.clone().into_bytes()), log, lease.lost.clone()).await {
        Ok(st) => exited(st, "the process"),
        Err(e) => Outcome::failed(127, format!("could not start `{}`: {e}", s.argv[0])),
    }
}
