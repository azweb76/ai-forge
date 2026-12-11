//! Git status of `FORGE_FACTORY`, for the console. Forge reads it and never commits.

use serde_json::{Value, json};
use std::path::Path;
use std::process::{Command, Stdio};

fn git(root: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status.success().then_some(out.stdout)
}

fn line(bytes: Vec<u8>) -> Option<String> {
    let s = String::from_utf8(bytes).ok()?.trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// The branch, the commit, and the uncommitted changes under `root`, with paths relative to
/// `root`. `None` when `root` is not in a git checkout or git is not installed.
pub fn status(root: &Path) -> Option<Value> {
    let prefix = String::from_utf8(git(root, &["rev-parse", "--show-prefix"])?)
        .ok()?
        .trim()
        .to_string();
    let commit = git(root, &["rev-parse", "HEAD"]).and_then(line);
    let branch = git(root, &["symbolic-ref", "--quiet", "--short", "HEAD"]).and_then(line);
    let raw = git(
        root,
        &["status", "--porcelain=v1", "-z", "--untracked-files=all", "--", "."],
    )?;
    let mut changes = Vec::new();
    let mut entries = raw.split(|b| *b == 0).filter(|e| !e.is_empty());
    while let Some(e) = entries.next() {
        if e.len() < 4 {
            continue;
        }
        let code = String::from_utf8_lossy(&e[..2]).to_string();
        let path = String::from_utf8_lossy(&e[3..]).to_string();
        // A rename or copy is followed by its source path.
        if code.starts_with(['R', 'C']) {
            entries.next();
        }
        let path = path.strip_prefix(&prefix).unwrap_or(&path).to_string();
        changes.push(json!({ "path": path, "status": code }));
    }
    let mut v = json!({ "dirty": !changes.is_empty(), "changes": changes });
    if let Some(c) = commit {
        v["commit"] = json!(c);
    }
    if let Some(b) = branch {
        v["branch"] = json!(b);
    }
    Some(v)
}
