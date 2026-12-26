//! Factory changes (phase 10 with phase 11): console edits published as a pull request against
//! the factory's own repository.
//!
//! A console edit writes the live tree at once, as before. With `git.publish: pull-request` on
//! the factory, Publish commits the changed files under the factory's directory on
//! `forge/factory/<factory>/<change>`, pushes that branch with a credential minted for the
//! factory's repository, and opens (or updates) one pull request to the base branch. Forge never
//! pushes to the base branch, never merges and never force-pushes.

use crate::api_runs::{body, caller, json_ok, segment};
use crate::codehost::{Access, Api, PrError};
use crate::hosts::{self, Host, RepoId};
use crate::runs;
use crate::server::{AppState, Caller, factory_ctx, problem};
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use base64::Engine;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

/// The most diff text `getFactoryChanges` returns.
const DIFF_CAP: usize = 256 * 1024;

/// The `git` block on a factory.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct FactoryGit {
    pub repository: RepoTarget,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default = "no_publish")]
    pub publish: String,
}

fn no_publish() -> String {
    "none".into()
}

/// A `RepositoryTarget` that names a repository outright: `{host, owner, name}` or `url`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RepoTarget {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

impl RepoTarget {
    pub fn id(&self) -> Result<RepoId, String> {
        if let Some(u) = &self.url {
            return hosts::parse_url(u);
        }
        match (&self.host, &self.owner, &self.name) {
            (Some(h), Some(o), Some(n)) => hosts::parse_path(&format!("{h}/{o}/{n}")),
            _ => Err("git.repository needs {host, owner, name} or url".into()),
        }
    }
}

// ---- git ----------------------------------------------------------------------------------

struct Git<'a> {
    root: &'a Path,
}

impl Git<'_> {
    fn cmd(&self, auth: Option<(&str, &str)>) -> Command {
        let mut c = Command::new("git");
        c.args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "credential.helper=",
        ])
        .arg("-C")
        .arg(self.root)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdin(Stdio::null());
        if let Some((u, t)) = auth {
            let b = base64::engine::general_purpose::STANDARD.encode(format!("{u}:{t}"));
            c.env("GIT_CONFIG_COUNT", "1")
                .env("GIT_CONFIG_KEY_0", "http.extraHeader")
                .env("GIT_CONFIG_VALUE_0", format!("Authorization: Basic {b}"));
        }
        c
    }

    fn run_auth(&self, args: &[&str], auth: Option<(&str, &str)>) -> Result<String, String> {
        let out = self
            .cmd(auth)
            .args(args)
            .output()
            .map_err(|e| format!("git {}: {e}", args.first().unwrap_or(&"")))?;
        if !out.status.success() {
            let mut err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            if let Some((_, t)) = auth {
                err = err.replace(t, "[secret]");
            }
            return Err(format!("git {} failed: {err}", args.first().unwrap_or(&"")));
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
    }

    fn run(&self, args: &[&str]) -> Result<String, String> {
        self.run_auth(args, None)
    }

    fn ok(&self, args: &[&str]) -> bool {
        self.cmd(None)
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }

    fn branch(&self) -> Option<String> {
        self.run(&["symbolic-ref", "--quiet", "--short", "HEAD"]).ok()
    }

    fn head(&self) -> Option<String> {
        self.run(&["rev-parse", "HEAD"]).ok()
    }

    /// Whether anything under the factory's directory is uncommitted.
    fn dirty(&self) -> bool {
        self.run(&["status", "--porcelain", "--untracked-files=all", "--", "."])
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false)
    }

    fn origin(&self) -> Option<String> {
        self.run(&["remote", "get-url", "origin"]).ok()
    }

    /// The remote's default branch, from `origin/HEAD`.
    fn remote_default(&self) -> Option<String> {
        self.run(&["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"])
            .ok()
            .and_then(|s| s.strip_prefix("origin/").map(str::to_string))
    }
}

fn branch_ok(b: &str) -> bool {
    hosts::branch_prefix_ok(b) && !b.ends_with('/')
}

// ---- setup --------------------------------------------------------------------------------

/// Checks a `git` block for `putFactory`: the repository parses and its host is known, the
/// factory's directory is a git checkout whose origin is that repository, and, when publishing
/// is turned on, the tree is a clean checkout of the base branch.
pub async fn check_git(state: &Arc<AppState>, dir: &Path, g: &FactoryGit) -> Result<FactoryGit, Response> {
    let bad = |m: String| problem(StatusCode::BAD_REQUEST, m, json!({}));
    let id = g.repository.id().map_err(bad)?;
    if !matches!(g.publish.as_str(), "pull-request" | "none") {
        return Err(bad("git.publish must be pull-request or none".into()));
    }
    if let Some(b) = &g.base_branch
        && !branch_ok(b)
    {
        return Err(bad(format!("git.baseBranch `{b}` is not a plain branch name")));
    }
    let host = {
        let db = state.db();
        hosts::find(db.conn_ref(), &id.host).ok().flatten()
    };
    let Some(host) = host else {
        return Err(bad(format!(
            "{} is not a known code host; add it with putCodeHost",
            id.host
        )));
    };
    let dir = dir.to_path_buf();
    let g2 = g.clone();
    let res = tokio::task::spawn_blocking(move || -> Result<FactoryGit, String> {
        let git = Git { root: &dir };
        let origin = git
            .origin()
            .ok_or_else(|| format!("{} is not a git checkout with an `origin` remote", dir.display()))?;
        let same = hosts::parse_url(&origin).is_ok_and(|o| o == id) || origin == host.clone_url(&id.owner, &id.name);
        if !same {
            return Err(format!(
                "the work tree's origin is {origin}, not {}; git.repository must be the factory's own repository",
                id.path()
            ));
        }
        let mut g = g2;
        if g.base_branch.is_none() {
            g.base_branch = git.remote_default().or_else(|| git.branch());
        }
        if g.publish == "pull-request" {
            let base = g.base_branch.clone().unwrap_or_default();
            let on = git.branch().unwrap_or_default();
            let change_branch = on.starts_with("forge/factory/");
            if on != base && !change_branch {
                return Err(format!(
                    "the work tree is on `{on}`, not the base branch `{base}`; check out `{base}` before turning publishing on"
                ));
            }
            if git.dirty() && !change_branch {
                let files = git
                    .run(&["status", "--porcelain", "--untracked-files=all", "--", "."])
                    .unwrap_or_default();
                return Err(format!(
                    "the work tree has uncommitted changes; commit or discard them before turning publishing on: {}",
                    files.lines().map(str::trim).collect::<Vec<_>>().join(", ")
                ));
            }
        }
        Ok(g)
    })
    .await
    .map_err(|e| e.to_string());
    match res {
        Ok(Ok(g)) => Ok(g),
        Ok(Err(e)) | Err(e) => Err(problem(StatusCode::CONFLICT, e, json!({}))),
    }
}

// ---- views --------------------------------------------------------------------------------

const COLS: &str = "id, branch, base, head_commit, pr_number, pr_url, title, state, detail, created_at, updated_at";

fn change_view(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    let mut m = Map::new();
    m.insert("id".into(), json!(r.get::<_, String>(0)?));
    m.insert("branch".into(), json!(r.get::<_, String>(1)?));
    m.insert("base".into(), json!(r.get::<_, String>(2)?));
    runs::put(&mut m, "headCommit", r.get::<_, Option<String>>(3)?);
    let (n, u): (Option<i64>, Option<String>) = (r.get(4)?, r.get(5)?);
    if n.is_some() || u.is_some() {
        let mut pr = Map::new();
        runs::put(&mut pr, "number", n);
        runs::put(&mut pr, "url", u);
        m.insert("pullRequest".into(), Value::Object(pr));
    }
    runs::put(&mut m, "title", r.get::<_, Option<String>>(6)?);
    m.insert("state".into(), json!(r.get::<_, String>(7)?));
    runs::put(&mut m, "detail", r.get::<_, Option<String>>(8)?);
    m.insert("createdAt".into(), json!(runs::time(r.get(9)?)));
    m.insert("updatedAt".into(), json!(runs::time(r.get(10)?)));
    Ok(Value::Object(m))
}

struct Ctx {
    root: PathBuf,
    git: FactoryGit,
    repo: RepoId,
    host: Host,
}

fn conflict(m: impl Into<String>) -> Response {
    problem(StatusCode::CONFLICT, m, json!({}))
}

fn load(state: &Arc<AppState>, factory: &str) -> Result<Ctx, Response> {
    let db = state.db();
    let c = db.conn_ref();
    let (root, git): (String, Option<String>) = c
        .query_row("SELECT source, git FROM factories WHERE id = ?1", [factory], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .map_err(|_| problem(StatusCode::NOT_FOUND, format!("no factory `{factory}`"), json!({})))?;
    let git: FactoryGit = git.and_then(|g| serde_json::from_str(&g).ok()).ok_or_else(|| {
        conflict(format!(
            "factory `{factory}` has no git block; set git.repository with putFactory to publish its edits"
        ))
    })?;
    let repo = git.repository.id().map_err(conflict)?;
    let host = hosts::find(c, &repo.host)
        .ok()
        .flatten()
        .ok_or_else(|| conflict(format!("{} is not a known code host", repo.host)))?;
    Ok(Ctx {
        root: PathBuf::from(root),
        git,
        repo,
        host,
    })
}

fn base_of(ctx: &Ctx) -> String {
    ctx.git.base_branch.clone().unwrap_or_else(|| "main".into())
}

fn current(state: &Arc<AppState>, factory: &str) -> Option<Value> {
    let db = state.db();
    db.conn_ref()
        .query_row(
            &format!(
                "SELECT {COLS} FROM factory_changes WHERE factory_id = ?1 AND state IN ('open', 'changes_requested')
                 ORDER BY created_at DESC LIMIT 1"
            ),
            [factory],
            change_view,
        )
        .optional()
        .ok()
        .flatten()
}

// ---- handlers -----------------------------------------------------------------------------

/// `getFactoryChanges`.
pub async fn get_factory_changes(state: Arc<AppState>, req: Request) -> Response {
    let f = factory_ctx(&req).id;
    let ctx = match load(&state, &f) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let base = base_of(&ctx);
    let root = ctx.root.clone();
    let b2 = base.clone();
    let (files, diff) = tokio::task::spawn_blocking(move || {
        let git = Git { root: &root };
        let against = format!("refs/remotes/origin/{b2}");
        let against = if git.ok(&["rev-parse", "--verify", "--quiet", &against]) {
            against
        } else {
            format!("refs/heads/{b2}")
        };
        let mut files: Vec<Value> = Vec::new();
        for l in git
            .run(&["diff", "--name-status", "--relative", &against, "--", "."])
            .unwrap_or_default()
            .lines()
        {
            if let Some((st, path)) = l.split_once('\t') {
                files.push(json!({ "path": path, "status": st.trim() }));
            }
        }
        for p in git
            .run(&["ls-files", "--others", "--exclude-standard", "--", "."])
            .unwrap_or_default()
            .lines()
        {
            if !p.is_empty() {
                files.push(json!({ "path": p, "status": "??" }));
            }
        }
        let diff = git
            .run(&["diff", "--relative", &against, "--", "."])
            .unwrap_or_default();
        (files, runs::capped(&diff, DIFF_CAP))
    })
    .await
    .unwrap_or_default();
    let status = crate::git::status(&ctx.root);
    let cur = current(&state, &f);
    let earlier: Vec<Value> = {
        let db = state.db();
        let mut st = match db.conn_ref().prepare(&format!(
            "SELECT {COLS} FROM factory_changes WHERE factory_id = ?1 AND state NOT IN ('open', 'changes_requested')
             ORDER BY created_at DESC LIMIT 20"
        )) {
            Ok(s) => s,
            Err(_) => return problem(StatusCode::INTERNAL_SERVER_ERROR, "the database failed", json!({})),
        };
        st.query_map([&f], change_view)
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    };
    let mut git_json = serde_json::to_value(&ctx.git).unwrap_or(json!({}));
    git_json["baseBranch"] = json!(base);
    let mut v = json!({ "git": git_json, "files": files, "diff": diff, "earlier": earlier });
    if let Some(s) = status {
        v["status"] = s;
    }
    if let Some(c) = cur {
        v["current"] = c;
    }
    json_ok(v)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PublishReq {
    title: String,
    #[serde(default)]
    description: Option<String>,
}

/// `publishFactoryChanges`.
pub async fn publish_factory_changes(state: Arc<AppState>, req: Request) -> Response {
    let f = factory_ctx(&req).id;
    let who = match caller(&req) {
        Caller::Operator {
            hash: Some(hash),
            factories: None,
        } => format!("admin token {}", &hash[..hash.len().min(12)]),
        Caller::Operator { hash: Some(hash), .. } => format!("operator token {}", &hash[..hash.len().min(12)]),
        Caller::Operator { hash: None, .. } => "local admin".to_string(),
        _ => "Forge".into(),
    };
    let b: PublishReq = match body(req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    let title = b.title.trim().to_string();
    if title.is_empty() || title.len() > 256 {
        return problem(StatusCode::BAD_REQUEST, "title must be 1 to 256 characters", json!({}));
    }
    let ctx = match load(&state, &f) {
        Ok(c) => c,
        Err(r) => return r,
    };
    if ctx.git.publish != "pull-request" {
        return conflict(format!(
            "factory `{f}` has git.publish `{}`; set it to pull-request with putFactory to publish",
            ctx.git.publish
        ));
    }
    let secrets = {
        let s = state.clone();
        move |n: &str| s.secret(n)
    };
    let api = Api {
        http: crate::contrib::http(),
        host: &ctx.host,
        secrets: &secrets,
    };
    // Fork mode is refused: Forge must be able to write to the factory's repository.
    let (_, can_write) = match api.repo(&ctx.repo).await {
        Ok(x) => x,
        Err(e) => return problem(StatusCode::BAD_GATEWAY, e, json!({})),
    };
    if !can_write {
        return conflict(format!(
            "code host {}'s credential cannot write to {}; factory changes are never published from a fork",
            ctx.host.host,
            ctx.repo.path()
        ));
    }
    let token = match api.session_token(&ctx.repo, Access::Write).await {
        Ok(Some(t)) => t,
        Ok(None) => return conflict(format!("code host {} has no credential", ctx.host.host)),
        Err(e) => return problem(StatusCode::BAD_GATEWAY, e, json!({})),
    };
    let base = base_of(&ctx);
    let existing = current(&state, &f);
    let (change_id, branch) = match &existing {
        Some(c) => (
            c["id"].as_str().unwrap_or_default().to_string(),
            c["branch"].as_str().unwrap_or_default().to_string(),
        ),
        None => {
            let id = runs::new_id("chg");
            let b = format!("forge/factory/{f}/{id}");
            (id, b)
        }
    };
    let author = ctx.host.spec.author.clone().unwrap_or(hosts::Author {
        name: "Forge".into(),
        email: "forge@localhost".into(),
    });
    let push_url = ctx.host.clone_url(&ctx.repo.owner, &ctx.repo.name);
    let root = ctx.root.clone();
    let (t2, d2, br, base2) = (
        title.clone(),
        b.description.clone().unwrap_or_default(),
        branch.clone(),
        base.clone(),
    );
    let (user, tok) = (token.username.clone(), token.token.clone());
    let pushed = {
        let st = state.clone();
        let push_url = push_url.clone();
        tokio::task::spawn_blocking(move || -> Result<String, String> {
            let _w = st.factory_write_lock();
            let git = Git { root: &root };
            let origin = git.origin().unwrap_or(push_url.clone());
            if git.branch().as_deref() != Some(br.as_str()) {
                git.run(&["checkout", "--quiet", "-B", &br])?;
            }
            git.run(&["add", "-A", "--", "."])?;
            let staged = !git.ok(&["diff", "--cached", "--quiet", "--", "."]);
            if staged {
                let msg = format!(
                    "{t2}\n\n{}Published from the Forge console by {who}.",
                    if d2.trim().is_empty() {
                        String::new()
                    } else {
                        format!("{}\n\n", d2.trim())
                    }
                );
                let mut c = git.cmd(None);
                c.args(["commit", "--quiet", "--no-verify", "-m", &msg, "--", "."])
                    .env("GIT_AUTHOR_NAME", &author.name)
                    .env("GIT_AUTHOR_EMAIL", &author.email)
                    .env("GIT_COMMITTER_NAME", &author.name)
                    .env("GIT_COMMITTER_EMAIL", &author.email);
                let out = c.output().map_err(|e| e.to_string())?;
                if !out.status.success() {
                    return Err(format!(
                        "git commit failed: {}",
                        String::from_utf8_lossy(&out.stderr).trim()
                    ));
                }
            }
            let ahead = git
                .run(&["rev-list", "--count", &format!("refs/remotes/origin/{base2}..HEAD")])
                .or_else(|_| git.run(&["rev-list", "--count", &format!("refs/heads/{base2}..HEAD")]))
                .unwrap_or_else(|_| "1".into());
            if ahead.trim() == "0" {
                // Nothing to publish: go back to the base branch.
                let _ = git.run(&["checkout", "--quiet", &base2]);
                let _ = git.run(&["branch", "-D", &br]);
                return Err("nothing to publish: the factory's tree matches the base branch".into());
            }
            git.run_auth(
                &[
                    "push",
                    "--quiet",
                    "--",
                    &origin,
                    &format!("refs/heads/{br}:refs/heads/{br}"),
                ],
                Some((&user, &tok)),
            )?;
            git.head().ok_or_else(|| "no HEAD after the commit".to_string())
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()))
    };
    let head = match pushed {
        Ok(h) => h,
        Err(e) if e.starts_with("nothing to publish") => return conflict(e),
        Err(e) => return problem(StatusCode::BAD_GATEWAY, e, json!({})),
    };
    state.forget_status(&f);
    // Record the change, then open or update the pull request.
    let (cid, fid, br, base3, h2, t3) = (
        change_id.clone(),
        f.clone(),
        branch.clone(),
        base.clone(),
        head.clone(),
        title.clone(),
    );
    let _ = crate::contrib::db(&state, move |tx, env| {
        tx.execute(
            "INSERT INTO factory_changes (id, factory_id, branch, base, head_commit, published_commit, title, state, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6, 'open', ?7, ?7)
             ON CONFLICT (id) DO UPDATE SET head_commit = excluded.head_commit, published_commit = excluded.published_commit,
                 title = excluded.title, updated_at = excluded.updated_at, detail = NULL",
            params![cid, fid, br, base3, h2, t3, env.now],
        )?;
        Ok(())
    })
    .await;
    let mut detail: Option<String> = None;
    let mut pr: Option<(i64, String)> = None;
    if ctx.host.has_pull_requests() {
        let body = format!(
            "{}\n\n---\nPublished from the Forge console for factory `{f}`. A person reviews and merges; Forge never merges.",
            b.description.clone().unwrap_or_default().trim()
        );
        match api
            .open_or_update(&ctx.repo, &ctx.repo, &branch, &base, &title, &body, false, &[], &[])
            .await
        {
            Ok((p, _)) => pr = Some((p.number, p.url)),
            Err(PrError::NoCommits) => detail = Some("the branch has no commits ahead of the base".into()),
            Err(PrError::Failed(e)) => detail = Some(e),
        }
    } else {
        detail = Some("a `git` host has no pull request API; the change ends at the pushed branch".into());
    }
    let cid = change_id.clone();
    let res = crate::contrib::db(&state, move |tx, env| {
        if let Some((n, u)) = &pr {
            tx.execute(
                "UPDATE factory_changes SET pr_number = ?2, pr_url = ?3, updated_at = ?4 WHERE id = ?1",
                params![cid, n, u, env.now],
            )?;
        }
        tx.execute(
            "UPDATE factory_changes SET detail = ?2 WHERE id = ?1",
            params![cid, detail],
        )?;
        Ok(tx.query_row(
            &format!("SELECT {COLS} FROM factory_changes WHERE id = ?1"),
            [&cid],
            change_view,
        )?)
    })
    .await;
    match res {
        Ok(v) => json_ok(v),
        Err(e) => problem(StatusCode::INTERNAL_SERVER_ERROR, e, json!({})),
    }
}

/// `discardFactoryChange`: closes the pull request when it is open, and resets the tree to the
/// base branch.
pub async fn discard_factory_change(state: Arc<AppState>, req: Request) -> Response {
    let f = factory_ctx(&req).id;
    let id = segment(&req, 4);
    let ctx = match load(&state, &f) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let row = {
        let db = state.db();
        db.conn_ref()
            .query_row(
                "SELECT branch, base, pr_number, state FROM factory_changes WHERE id = ?1 AND factory_id = ?2",
                params![id, f],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<i64>>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                },
            )
            .optional()
            .ok()
            .flatten()
    };
    let Some((branch, base, pr, st)) = row else {
        return problem(
            StatusCode::NOT_FOUND,
            format!("no change {id} in factory `{f}`"),
            json!({}),
        );
    };
    if matches!(st.as_str(), "merged" | "discarded") {
        return conflict(format!("change {id} is {st}"));
    }
    let secrets = {
        let s = state.clone();
        move |n: &str| s.secret(n)
    };
    let api = Api {
        http: crate::contrib::http(),
        host: &ctx.host,
        secrets: &secrets,
    };
    if let Some(n) = pr
        && st != "closed"
        && let Err(e) = api.close_pull_request(&ctx.repo, n).await
    {
        return problem(
            StatusCode::BAD_GATEWAY,
            format!("could not close the pull request: {e}"),
            json!({}),
        );
    }
    let _ = api.delete_branch(&ctx.repo, &branch).await;
    let root = ctx.root.clone();
    let reset = {
        let st = state.clone();
        let (base, branch) = (base.clone(), branch.clone());
        tokio::task::spawn_blocking(move || -> Result<(), String> {
            let _w = st.factory_write_lock();
            let git = Git { root: &root };
            let target = if git.ok(&[
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("refs/remotes/origin/{base}"),
            ]) {
                format!("refs/remotes/origin/{base}")
            } else {
                format!("refs/heads/{base}")
            };
            git.run(&["checkout", "--quiet", "-f", "-B", &base, &target])?;
            git.run(&["clean", "-fdq", "--", "."])?;
            let _ = git.run(&["branch", "-D", &branch]);
            Ok(())
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()))
    };
    if let Err(e) = reset {
        return problem(StatusCode::INTERNAL_SERVER_ERROR, e, json!({}));
    }
    state.forget_status(&f);
    let res = crate::contrib::db(&state, move |tx, env| {
        tx.execute(
            "UPDATE factory_changes SET state = 'discarded', updated_at = ?2 WHERE id = ?1",
            params![id, env.now],
        )?;
        Ok(tx.query_row(
            &format!("SELECT {COLS} FROM factory_changes WHERE id = ?1"),
            [&id],
            change_view,
        )?)
    })
    .await;
    match res {
        Ok(v) => json_ok(v),
        Err(e) => problem(StatusCode::INTERNAL_SERVER_ERROR, e, json!({})),
    }
}

/// `syncFactory`: fetches the base branch and fast-forwards a tree with no pending change.
pub async fn sync_factory(state: Arc<AppState>, req: Request) -> Response {
    let f = factory_ctx(&req).id;
    let ctx = match load(&state, &f) {
        Ok(c) => c,
        Err(r) => return r,
    };
    if let Some(c) = current(&state, &f) {
        return conflict(format!(
            "factory `{f}` has a pending change ({}); publish and merge it, or discard it, first",
            c["id"].as_str().unwrap_or("")
        ));
    }
    let secrets = {
        let s = state.clone();
        move |n: &str| s.secret(n)
    };
    let api = Api {
        http: crate::contrib::http(),
        host: &ctx.host,
        secrets: &secrets,
    };
    let read = api.session_token(&ctx.repo, Access::Read).await.ok().flatten();
    let base = base_of(&ctx);
    let root = ctx.root.clone();
    let res = {
        let st = state.clone();
        tokio::task::spawn_blocking(move || {
            let _w = st.factory_write_lock();
            fast_forward(
                &root,
                &base,
                read.as_ref().map(|m| (m.username.as_str(), m.token.as_str())),
            )
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()))
    };
    if let Err(e) = res {
        return conflict(e);
    }
    state.forget_status(&f);
    json_ok(crate::git::status(&ctx.root).unwrap_or(json!({ "dirty": false, "changes": [] })))
}

/// Fetches `base` from origin and fast-forwards the tree to it. Refused when the tree has edits.
fn fast_forward(root: &Path, base: &str, auth: Option<(&str, &str)>) -> Result<(), String> {
    let git = Git { root };
    if git.dirty() {
        return Err("the factory's tree has uncommitted edits; publish or discard them first".into());
    }
    git.run_auth(
        &[
            "fetch",
            "--quiet",
            "origin",
            &format!("+refs/heads/{base}:refs/remotes/origin/{base}"),
        ],
        auth,
    )?;
    if git.branch().as_deref() != Some(base) {
        git.run(&["checkout", "--quiet", base])?;
    }
    git.run(&["merge", "--quiet", "--ff-only", &format!("refs/remotes/origin/{base}")])
        .map(|_| ())
        .map_err(|e| format!("the base branch cannot be fast-forwarded: {e}"))
}

// ---- following changes --------------------------------------------------------------------

/// Polls open factory changes, and applies a merged or closed one.
pub async fn sweep(state: &Arc<AppState>) {
    let due: Vec<(String, String, i64)> = {
        let now = state.now();
        let db = state.db();
        let mut st = match db.conn_ref().prepare(
            "SELECT id, factory_id, pr_number FROM factory_changes
             WHERE state IN ('open', 'changes_requested') AND pr_number IS NOT NULL
               AND (checked_at IS NULL OR checked_at < ?1)",
        ) {
            Ok(s) => s,
            Err(_) => return,
        };
        st.query_map([now - crate::contrib::POLL_MS], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .map(|rows| rows.filter_map(Result::ok).collect())
        .unwrap_or_default()
    };
    for (id, factory, number) in due {
        let Ok(ctx) = load(state, &factory) else { continue };
        let secrets = {
            let s = state.clone();
            move |n: &str| s.secret(n)
        };
        let api = Api {
            http: crate::contrib::http(),
            host: &ctx.host,
            secrets: &secrets,
        };
        let st = match api.pull_request(&ctx.repo, number, false).await {
            Ok(pr) if pr.state == "open" && pr.changes_requested => "changes_requested".to_string(),
            Ok(pr) => pr.state,
            Err(_) => continue,
        };
        apply(state, &id, &st).await;
    }
}

/// Moves a change to a pull request's state. A merged change fast-forwards the tree to the base
/// branch when the tree has no edits since the change was published.
pub async fn apply(state: &Arc<AppState>, id: &str, new_state: &str) {
    let row = {
        let db = state.db();
        db.conn_ref()
            .query_row(
                "SELECT factory_id, branch, base, published_commit, state FROM factory_changes WHERE id = ?1",
                [id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, Option<String>>(3)?,
                        r.get::<_, String>(4)?,
                    ))
                },
            )
            .optional()
            .ok()
            .flatten()
    };
    let Some((factory, branch, base, published, old)) = row else {
        return;
    };
    let mut detail: Option<String> = None;
    if new_state == "merged" && old != "merged" {
        let Ok(ctx) = load(state, &factory) else { return };
        let secrets = {
            let s = state.clone();
            move |n: &str| s.secret(n)
        };
        let api = Api {
            http: crate::contrib::http(),
            host: &ctx.host,
            secrets: &secrets,
        };
        let read = api.session_token(&ctx.repo, Access::Read).await.ok().flatten();
        let root = ctx.root.clone();
        let res = {
            let st = state.clone();
            let (base, branch, published) = (base.clone(), branch.clone(), published.clone());
            tokio::task::spawn_blocking(move || -> Result<(), String> {
                let _w = st.factory_write_lock();
                let git = Git { root: &root };
                let untouched = git.head() == published && !git.dirty();
                if !untouched {
                    return Err("merged, local edits: the tree changed after the change was published".into());
                }
                git.run(&["checkout", "--quiet", "-B", &base, "HEAD"]).ok();
                fast_forward(
                    &root,
                    &base,
                    read.as_ref().map(|m| (m.username.as_str(), m.token.as_str())),
                )
                .or_else(|_| {
                    // A squash merge is not a fast-forward of the change branch: take the base.
                    git.run(&[
                        "checkout",
                        "--quiet",
                        "-f",
                        "-B",
                        &base,
                        &format!("refs/remotes/origin/{base}"),
                    ])
                    .map(|_| ())
                })?;
                let _ = git.run(&["branch", "-D", &branch]);
                Ok(())
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()))
        };
        if let Err(e) = res {
            detail = Some(e);
        }
        let _ = api.delete_branch(&ctx.repo, &branch).await;
        state.forget_status(&factory);
    } else if new_state == "closed" && old != "closed" {
        detail =
            Some("closed without merging; the live tree still holds the edits. Discard the change to reset it".into());
    }
    let (id, ns) = (id.to_string(), new_state.to_string());
    let _ = crate::contrib::db(state, move |tx, env| {
        tx.execute(
            "UPDATE factory_changes SET state = ?2, detail = COALESCE(?3, detail), checked_at = ?4,
                    updated_at = CASE WHEN state = ?2 THEN updated_at ELSE ?4 END WHERE id = ?1",
            params![id, ns, detail, env.now],
        )?;
        Ok(())
    })
    .await;
}

/// A GitHub pull request event for a factory change. Returns what it changed.
pub async fn on_github_event(state: &Arc<AppState>, repo: &RepoId, number: i64, new_state: &str) -> Option<String> {
    let ids: Vec<(String, String)> = {
        let db = state.db();
        let mut st = db
            .conn_ref()
            .prepare("SELECT c.id, f.git FROM factory_changes c JOIN factories f ON f.id = c.factory_id WHERE c.pr_number = ?1")
            .ok()?;
        st.query_map([number], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?.unwrap_or_default(),
            ))
        })
        .ok()?
        .filter_map(Result::ok)
        .collect()
    };
    let mut hit = Vec::new();
    for (id, git) in ids {
        let same = serde_json::from_str::<FactoryGit>(&git)
            .ok()
            .and_then(|g| g.repository.id().ok())
            .is_some_and(|r| &r == repo);
        if same {
            apply(state, &id, new_state).await;
            hit.push(id);
        }
    }
    (!hit.is_empty()).then(|| format!("factory change {} is now {new_state}", hit.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets() {
        let t: RepoTarget = serde_json::from_value(json!({ "url": "https://github.com/acme/factory" })).unwrap();
        assert_eq!(t.id().unwrap().path(), "github.com/acme/factory");
        let t: RepoTarget = serde_json::from_value(json!({ "host": "github.com", "owner": "a" })).unwrap();
        assert!(t.id().is_err());
    }
}
