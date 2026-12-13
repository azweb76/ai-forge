//! What a stage session committed in its repositories, sent with its result so a judge can read
//! the change itself and not only what the stage says it did.
//!
//! The diff runs from the commit each repository started on to its `HEAD` after the session.
//! Both are trees, so git reads no work tree and runs no clean or smudge filter; external diff
//! drivers, textconv, hooks and fsmonitor are turned off. That matters for the docker provider,
//! whose container could write the repository's `.git/config`.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncReadExt;

/// The most diff text a result carries, and the most the server keeps.
pub const CAP: usize = 64 * 1024;

/// One repository's place in the workspace and the commit it started on.
#[derive(Debug, Clone)]
pub struct Start {
    pub dir: PathBuf,
    pub label: String,
    pub commit: String,
}

fn git(dir: &Path) -> tokio::process::Command {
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
        "-C",
    ])
    .arg(dir)
    .env("GIT_TERMINAL_PROMPT", "0")
    .env("GIT_PAGER", "cat")
    .env("GIT_CONFIG_NOSYSTEM", "1")
    .stdin(Stdio::null())
    .kill_on_drop(true);
    c
}

/// The commit `dir` has checked out.
pub async fn head(dir: &Path) -> Option<String> {
    let out = git(dir)
        .args(["rev-parse", "--verify", "HEAD^{commit}"])
        .output()
        .await
        .ok()?;
    let sha = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (out.status.success() && !sha.is_empty() && sha.chars().all(|c| c.is_ascii_hexdigit())).then_some(sha)
}

/// The diff of every repository from its start to its `HEAD`, each under a `# label` line, cut
/// at [`CAP`] bytes. `None` when nothing was committed or git could not read a repository.
pub async fn committed(starts: &[Start]) -> Option<String> {
    let mut out = String::new();
    let mut cut = false;
    for s in starts {
        let Some(text) = one(s, CAP + 1).await else { continue };
        if text.trim().is_empty() {
            continue;
        }
        out.push_str(&format!("# {}\n", s.label));
        out.push_str(&text);
        if !out.ends_with('\n') {
            out.push('\n');
        }
        if out.len() > CAP {
            cut = true;
            break;
        }
    }
    if out.is_empty() {
        return None;
    }
    if cut || out.len() > CAP {
        let mut end = CAP;
        while !out.is_char_boundary(end) {
            end -= 1;
        }
        out.truncate(end);
        out.push_str(&format!("\n[the diff was cut at {} KiB]\n", CAP / 1024));
    }
    Some(out)
}

/// At most `limit` bytes of one repository's diff.
async fn one(s: &Start, limit: usize) -> Option<String> {
    let mut child = git(&s.dir)
        .args([
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--find-renames",
            &s.commit,
            "HEAD",
            "--",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let mut buf = Vec::new();
    let read = async {
        let mut chunk = [0u8; 8192];
        while buf.len() < limit {
            let n = stdout.read(&mut chunk).await.ok()?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
        }
        Some(())
    };
    tokio::time::timeout(Duration::from_secs(60), read).await.ok()??;
    if buf.len() >= limit {
        let _ = child.kill().await;
    } else if !child.wait().await.ok()?.success() {
        return None;
    }
    buf.truncate(limit);
    Some(String::from_utf8_lossy(&buf).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn run(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.test"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// A directory removed when dropped.
    struct Dir(PathBuf);
    impl Dir {
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    async fn repo() -> (Dir, Start) {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let d = Dir(std::env::temp_dir().join(format!("forge-diff-{}-{n}", std::process::id())));
        let _ = std::fs::remove_dir_all(d.path());
        std::fs::create_dir_all(d.path()).unwrap();
        run(d.path(), &["init", "-q"]);
        std::fs::write(d.path().join("a.txt"), "one\n").unwrap();
        run(d.path(), &["add", "."]);
        run(d.path(), &["commit", "-q", "-m", "first"]);
        let commit = head(d.path()).await.unwrap();
        let s = Start {
            dir: d.path().to_path_buf(),
            label: "acme/widgets".into(),
            commit,
        };
        (d, s)
    }

    #[tokio::test]
    async fn commits_after_the_start_are_the_diff_and_the_work_tree_is_not() {
        let (d, s) = repo().await;
        assert_eq!(committed(std::slice::from_ref(&s)).await, None);
        std::fs::write(d.path().join("a.txt"), "two\n").unwrap();
        run(d.path(), &["commit", "-q", "-am", "second"]);
        std::fs::write(d.path().join("loose.txt"), "never committed\n").unwrap();
        let text = committed(&[s]).await.unwrap();
        assert!(text.starts_with("# acme/widgets\n"), "{text}");
        assert!(text.contains("-one\n+two"), "{text}");
        assert!(!text.contains("loose"), "{text}");
    }

    #[tokio::test]
    async fn a_large_diff_is_cut() {
        let (d, s) = repo().await;
        std::fs::write(d.path().join("big.txt"), "line\n".repeat(30_000)).unwrap();
        run(d.path(), &["add", "."]);
        run(d.path(), &["commit", "-q", "-m", "big"]);
        let text = committed(&[s]).await.unwrap();
        assert!(text.len() <= CAP + 64, "{}", text.len());
        assert!(
            text.ends_with("[the diff was cut at 64 KiB]\n"),
            "{}",
            &text[text.len() - 80..]
        );
    }

    #[tokio::test]
    async fn the_repository_config_runs_no_diff_command() {
        let (d, s) = repo().await;
        let marker = d.path().join("ran");
        run(
            d.path(),
            &[
                "config",
                "diff.external",
                &format!("sh -c 'touch {}'", marker.display()),
            ],
        );
        run(
            d.path(),
            &["config", "core.fsmonitor", &format!("touch {}", marker.display())],
        );
        std::fs::write(d.path().join("a.txt"), "two\n").unwrap();
        run(
            d.path(),
            &["-c", "core.fsmonitor=false", "commit", "-q", "-am", "second"],
        );
        let text = committed(&[s]).await.unwrap();
        assert!(text.contains("+two"), "{text}");
        assert!(!marker.exists());
    }
}
