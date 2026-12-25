//! Managed contributions (phase 10): the runner clones with the session's read credential,
//! checks out the run's branch, and after the agent exits pushes that branch, and only that
//! branch, with the write credential. The agent never sees the write token.
//!
//! The push runs from a fresh bare repository outside the workspace, which fetches the branch
//! from the agent's clone. So nothing the agent wrote into the clone's `.git/config` (an
//! `insteadOf`, a credential helper, a hook path) applies to the push, and no hook runs.

use crate::client::types::GitCredential;
use anyhow::{Context, bail};
use base64::Engine;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

/// A user name and token for one git host.
#[derive(Debug, Clone)]
pub struct Basic {
    pub username: String,
    pub token: String,
}

/// What to push for one repository.
#[derive(Debug, Clone)]
pub struct Plan {
    /// The agent's clone.
    pub dir: PathBuf,
    /// The target repository, as the server names it.
    pub host: String,
    pub owner: String,
    pub name: String,
    /// Where the branch goes: the target, or a fork.
    pub url: String,
    pub branch: String,
    pub base: String,
    pub auth: Basic,
    /// The branch's commit on the push remote before this session, when it existed.
    pub remote_head: Option<String>,
    /// The commit the session started on.
    pub start: String,
}

/// A git command with hooks, fsmonitor, pagers, prompts and system config turned off. With
/// `auth`, the token goes in an `Authorization` header through the environment, never in argv,
/// a URL or a config file.
pub fn git(dir: Option<&Path>, auth: Option<&Basic>) -> tokio::process::Command {
    let mut c = tokio::process::Command::new("git");
    c.args([
        "-c",
        "core.fsmonitor=false",
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "core.pager=cat",
        "-c",
        "safe.directory=*",
        "-c",
        "credential.helper=",
    ]);
    if let Some(d) = dir {
        c.arg("-C").arg(d);
    }
    c.env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_PAGER", "cat")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("GIT_ASKPASS")
        .env_remove("SSH_ASKPASS")
        .stdin(Stdio::null())
        .kill_on_drop(true);
    if let Some(a) = auth {
        let basic = base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", a.username, a.token));
        c.env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", "http.extraHeader")
            .env("GIT_CONFIG_VALUE_0", format!("Authorization: Basic {basic}"));
    }
    c
}

async fn run(mut c: tokio::process::Command, what: &str) -> anyhow::Result<String> {
    let out = c.output().await.with_context(|| format!("run git {what}"))?;
    if !out.status.success() {
        bail!("git {what} failed: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// A branch name the runner will check out and push: plain, and never an option.
pub fn branch_ok(b: &str) -> bool {
    !b.is_empty()
        && !b.starts_with(['-', '/', '.'])
        && !b.contains("..")
        && !b.ends_with(['/', '.'])
        && b.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '/' | '.'))
}

fn clone_command(url: &str, dest: &Path, cred: Option<&GitCredential>) -> tokio::process::Command {
    let read = cred.and_then(|g| g.read.as_ref());
    let local_login = read.is_some_and(|t| t.method.as_deref() == Some("localLogin"));
    // A runner's FORGE_AGENT_REPO_URL can override the URL in the claim.
    let auth = read
        .filter(|_| {
            !local_login
                || cred.is_some_and(|g| {
                    g.host == "github.com" && url == format!("https://github.com/{}/{}.git", g.owner, g.name)
                })
        })
        .map(|t| Basic {
            username: t.username.clone(),
            token: t.token.clone(),
        });
    let mut c = git(None, auth.as_ref());
    if local_login && auth.is_some() {
        // Don't let a global insteadOf rewrite or an HTTP redirect forward the
        // user's GitHub login to another host.
        c.env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env_remove("GIT_CONFIG_PARAMETERS")
            .env_remove("GIT_CURL_VERBOSE")
            .env("GIT_CONFIG_KEY_0", "http.https://github.com/.extraHeader")
            .args(["-c", "http.followRedirects=false"]);
        // Git tracing can write headers and configuration directly to files.
        for (name, _) in std::env::vars_os().filter(|(name, _)| name.to_string_lossy().starts_with("GIT_TRACE")) {
            c.env_remove(name);
        }
    }
    c.args(["clone", "--quiet", "--", url]).arg(dest);
    c
}

/// Clones the repository using only the claim's read credential.
pub async fn clone(url: &str, dest: &Path, cred: Option<&GitCredential>) -> anyhow::Result<()> {
    let result = run(clone_command(url, dest, cred), "clone").await;
    match cred.and_then(|g| g.read.as_ref()) {
        Some(read) if read.method.as_deref() == Some("localLogin") && !read.token.is_empty() => result
            .map(|_| ())
            .map_err(|err| anyhow::anyhow!(redact_login(&format!("{err:#}"), read))),
        _ => result.map(|_| ()),
    }
}

fn redact_login(message: &str, read: &crate::client::types::GitToken) -> String {
    let header = base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", read.username, read.token));
    message
        .replace(&header, "[redacted]")
        .replace(&read.token, "[redacted]")
}

/// Checks out the run's branch: the one on the push remote when an earlier visit pushed it, else
/// a new branch at the current commit. Returns the remote branch's commit when it existed.
pub async fn checkout(dir: &Path, url: &str, branch: &str, auth: &Basic) -> anyhow::Result<Option<String>> {
    if !branch_ok(branch) {
        bail!("the branch `{branch}` is not a plain branch name");
    }
    let tracking = format!("refs/remotes/forge/{branch}");
    let mut f = git(Some(dir), Some(auth));
    f.args(["fetch", "--quiet", "--no-tags", "--", url])
        .arg(format!("+refs/heads/{branch}:{tracking}"));
    let fetched = f.output().await.context("run git fetch")?;
    if fetched.status.success() {
        let mut c = git(Some(dir), None);
        c.args(["checkout", "--quiet", "-B", branch, &tracking, "--"]);
        run(c, "checkout").await?;
        let mut r = git(Some(dir), None);
        r.args(["rev-parse", "--verify", &format!("{tracking}^{{commit}}")]);
        return Ok(Some(run(r, "rev-parse").await?));
    }
    let err = String::from_utf8_lossy(&fetched.stderr);
    // "couldn't find remote ref" means the branch is new; anything else is a real failure.
    if !(err.contains("couldn't find remote ref") || err.contains("not found") || err.contains("no such ref")) {
        bail!("git fetch {branch} failed: {}", err.trim());
    }
    let mut c = git(Some(dir), None);
    c.args(["checkout", "--quiet", "-B", branch, "--"]);
    run(c, "checkout").await?;
    Ok(None)
}

/// Pushes the plan's branch when it moved. Returns the pushed commit, or `None` when the session
/// added nothing. `scratch` is an empty directory outside the workspace.
pub async fn push(plan: &Plan, scratch: &Path) -> anyhow::Result<Option<String>> {
    if !branch_ok(&plan.branch) || plan.branch == plan.base {
        bail!(
            "refusing to push `{}`: only the run's own branch is pushed, never the base",
            plan.branch
        );
    }
    let mut r = git(Some(&plan.dir), None);
    r.args([
        "rev-parse",
        "--verify",
        &format!("refs/heads/{}^{{commit}}", plan.branch),
    ]);
    let head = run(r, "rev-parse")
        .await
        .with_context(|| format!("the branch {} is gone from the clone", plan.branch))?;
    let unchanged = match &plan.remote_head {
        Some(h) => *h == head,
        None => head == plan.start,
    };
    if unchanged {
        return Ok(None);
    }
    std::fs::create_dir_all(scratch)?;
    let mut init = git(Some(scratch), None);
    init.args(["init", "--quiet", "--bare"]);
    run(init, "init").await?;
    let mut f = git(Some(scratch), None);
    f.args(["fetch", "--quiet", "--no-tags", "--"])
        .arg(&plan.dir)
        .arg(format!("refs/heads/{0}:refs/heads/{0}", plan.branch));
    run(f, "fetch from the clone").await?;
    let lease = format!(
        "--force-with-lease=refs/heads/{}:{}",
        plan.branch,
        plan.remote_head.as_deref().unwrap_or("")
    );
    let mut last = String::new();
    // A fork made moments ago can refuse the first push; try a few times.
    for attempt in 0..4 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_secs(2u64 << attempt)).await;
        }
        let mut p = git(Some(scratch), Some(&plan.auth));
        p.args(["push", "--quiet", "--porcelain", &lease, "--", &plan.url])
            .arg(format!("refs/heads/{0}:refs/heads/{0}", plan.branch));
        let out = p.output().await.context("run git push")?;
        if out.status.success() {
            return Ok(Some(head));
        }
        last = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if last.contains("stale info") || last.contains("rejected") {
            break;
        }
    }
    bail!("git push {} failed: {last}", plan.branch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_login_header_is_confined_to_the_github_checkout() {
        let url = "https://github.com/acme/tools.git";
        let fake = "fixture-local-login";
        let cred: GitCredential = serde_json::from_value(serde_json::json!({
            "host":"github.com", "owner":"acme", "name":"tools", "path":"repos/acme/tools",
            "cloneUrl":url, "read":{"method":"localLogin","username":"x-access-token","token":fake}
        }))
        .unwrap();
        for target in [
            url,
            "https://github.com.invalid/acme/tools.git",
            "https://github.com/acme/other.git",
        ] {
            let cmd = clone_command(target, Path::new("checkout"), Some(&cred));
            let git = cmd.as_std();
            let encoded = base64::engine::general_purpose::STANDARD.encode(format!("x-access-token:{fake}"));
            assert!(git.get_args().all(|a| {
                let arg = a.to_string_lossy();
                !arg.contains(fake) && !arg.contains(&encoded)
            }));
            let env = |key: &str| git.get_envs().find(|(k, _)| *k == key).and_then(|(_, v)| v);
            if target == url {
                assert!(env("GIT_CONFIG_VALUE_0").unwrap().to_string_lossy().ends_with(&encoded));
                assert_eq!(env("GIT_CONFIG_KEY_0").unwrap(), "http.https://github.com/.extraHeader");
                assert_eq!(env("GIT_CONFIG_GLOBAL").unwrap(), "/dev/null");
                assert!(git.get_args().any(|a| a == "http.followRedirects=false"));
                let error = redact_login(&format!("git error: {fake}, {encoded}"), cred.read.as_ref().unwrap());
                assert_eq!(error, "git error: [redacted], [redacted]");
            } else {
                assert!(env("GIT_CONFIG_VALUE_0").is_none());
            }
        }
    }

    #[test]
    fn branches() {
        assert!(branch_ok("forge/run_1"));
        assert!(!branch_ok("-f"));
        assert!(!branch_ok("a/../b"));
        assert!(!branch_ok("main:refs/heads/x"));
        assert!(!branch_ok(""));
    }
}
