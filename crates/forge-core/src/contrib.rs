//! Contributions (phase 10): a run's branch pushed to a repository and the pull request Forge
//! opens for it.
//!
//! The database side runs inside the engine's transactions ([`record_pushed`],
//! [`want_pull_request`]). The host side ([`session_credentials`], [`open_pending`], [`sweep`],
//! [`on_github_event`]) calls code hosts and so runs outside any transaction, with short
//! transactions before and after each call.

use crate::codehost::{self, Access, Api, PrError};
use crate::hosts::{self, Host, RepoId, WriteMode};
use crate::runs::{self, EngineError, Env, Pushed, SessionResult};
use crate::server::AppState;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

/// How often open pull requests are looked at on hosts that send no events.
pub const POLL_MS: i64 = 15 * 60 * 1000;
/// How long a failed attempt to open a pull request waits before the next.
pub const RETRY_MS: i64 = 5 * 60 * 1000;

pub(crate) fn http() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(codehost::client)
}

/// Runs `f` with the database on a blocking thread, in one transaction that commits on `Ok`.
pub(crate) async fn db<T: Send + 'static>(
    state: &Arc<AppState>,
    f: impl FnOnce(&Transaction, &Env) -> Result<T, EngineError> + Send + 'static,
) -> Result<T, String> {
    let state = state.clone();
    tokio::task::spawn_blocking(move || {
        let env = state.env();
        let mut db = state.db();
        let tx = db.conn().transaction().map_err(|e| e.to_string())?;
        let out = f(&tx, &env).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn host_of(conn: &Connection, name: &str) -> Option<Host> {
    hosts::find(conn, name).ok().flatten()
}

// ---- in the engine's transaction ----------------------------------------------------------

/// Records the branches a runner pushed. A contribution moves from `preparing` to `pushed`.
pub fn record_pushed(tx: &Transaction, env: &Env, run: &str, pushed: &[Pushed]) -> Result<(), EngineError> {
    for p in pushed {
        if p.head_commit.len() > 64 || !p.head_commit.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        tx.execute(
            "UPDATE contributions SET head_commit = ?5, updated_at = ?6,
                    state = CASE state WHEN 'preparing' THEN 'pushed' ELSE state END
             WHERE run_id = ?1 AND host = ?2 AND owner = ?3 AND name = ?4 AND branch = ?7",
            params![run, p.host, p.owner, p.name, p.head_commit, env.now, p.branch],
        )?;
    }
    Ok(())
}

fn first_line(s: &str, max: usize) -> Option<String> {
    s.lines()
        .map(|l| l.trim().trim_start_matches('#').trim())
        .find(|l| !l.is_empty())
        .map(|l| runs::truncate(l, max))
}

/// Marks the run's pushed contributions for a pull request, with the title and body the stage
/// wrote. [`open_pending`] opens them after the transaction commits.
pub fn want_pull_request(
    tx: &Transaction,
    env: &Env,
    run: &str,
    intent: &str,
    opr: &Value,
    result: &SessionResult,
) -> Result<(), EngineError> {
    let given = result.pull_request.as_ref().filter(|v| v.is_object());
    let field = |k: &str| {
        given
            .and_then(|g| g.get(k))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
    };
    let outputs = result.outputs.clone().unwrap_or_default();
    let title = match opr.get("title").and_then(Value::as_str) {
        Some(t) if t != "from-outputs" && !t.trim().is_empty() => t.to_string(),
        _ => field("title")
            .or_else(|| first_line(&outputs, 200))
            .or_else(|| first_line(intent, 200))
            .unwrap_or_else(|| format!("Forge run {run}")),
    };
    let body = field("body").unwrap_or(outputs);
    let options = json!({
        "draft": opr.get("draft").and_then(Value::as_bool).unwrap_or(false),
        "labels": opr.get("labels").cloned().unwrap_or(json!([])),
        "reviewers": opr.get("reviewers").cloned().unwrap_or(json!([])),
    });
    tx.execute(
        "UPDATE contributions SET pr_wanted = 1, pr_title = ?2, pr_body = ?3, pr_options = ?4, checked_at = NULL,
                                  updated_at = ?5
         WHERE run_id = ?1 AND head_commit IS NOT NULL AND state NOT IN ('merged', 'closed')",
        params![
            run,
            runs::truncate(&title, 256),
            runs::truncate(&body, 60000),
            options.to_string(),
            env.now
        ],
    )?;
    Ok(())
}

// ---- views --------------------------------------------------------------------------------

pub(crate) const COLS: &str = "id, factory_id, run_id, host, owner, name, mode, mode_reason, head_owner, branch, base,
     head_commit, pr_number, pr_url, state, detail, pr_wanted, branch_deleted, created_at, updated_at, checked_at, pr_title";

pub(crate) fn view(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    let mut m = Map::new();
    let s = |i: usize| -> rusqlite::Result<Option<String>> { r.get(i) };
    m.insert("id".into(), json!(r.get::<_, String>(0)?));
    m.insert("factory".into(), json!(r.get::<_, String>(1)?));
    m.insert("runId".into(), json!(r.get::<_, String>(2)?));
    let (host, owner, name): (String, String, String) = (r.get(3)?, r.get(4)?, r.get(5)?);
    m.insert(
        "repository".into(),
        json!({ "host": host, "owner": owner, "name": name }),
    );
    m.insert("mode".into(), json!(r.get::<_, String>(6)?));
    runs::put(&mut m, "modeReason", s(7)?);
    let head_owner = s(8)?.unwrap_or_else(|| owner.clone());
    m.insert(
        "head".into(),
        json!({ "host": host, "owner": head_owner, "name": name }),
    );
    m.insert("branch".into(), json!(r.get::<_, String>(9)?));
    runs::put(&mut m, "base", s(10)?);
    runs::put(&mut m, "headCommit", s(11)?);
    let num: Option<i64> = r.get(12)?;
    let url = s(13)?;
    if num.is_some() || url.is_some() {
        let mut pr = Map::new();
        runs::put(&mut pr, "number", num);
        runs::put(&mut pr, "url", url);
        runs::put(&mut pr, "title", s(21)?);
        m.insert("pullRequest".into(), Value::Object(pr));
    }
    m.insert("state".into(), json!(r.get::<_, String>(14)?));
    runs::put(&mut m, "detail", s(15)?);
    m.insert("pullRequestPending".into(), json!(r.get::<_, i64>(16)? != 0));
    m.insert("branchDeleted".into(), json!(r.get::<_, i64>(17)? != 0));
    m.insert("createdAt".into(), json!(runs::time(r.get(18)?)));
    m.insert("updatedAt".into(), json!(runs::time(r.get(19)?)));
    runs::put(&mut m, "checkedAt", runs::opt_time(r.get(20)?));
    Ok(Value::Object(m))
}

/// A run's contributions, for `getRun`.
pub fn for_run(conn: &Connection, run: &str) -> rusqlite::Result<Vec<Value>> {
    let mut st = conn.prepare(&format!(
        "SELECT {COLS} FROM contributions WHERE run_id = ?1 ORDER BY created_at, id"
    ))?;
    st.query_map([run], view)?.collect()
}

// ---- session credentials ------------------------------------------------------------------

/// What `claimSession` adds for git: one entry per repository, and the secrets an
/// `contribute: agent` session gets.
#[derive(Debug, Default)]
pub struct SessionGit {
    pub credentials: Vec<Value>,
    pub secrets: BTreeMap<String, String>,
}

struct Decided {
    mode: String,
    head: RepoId,
    base: String,
}

/// Mints the session's git credentials: a read token for each repository on a host with a
/// credential, and for a contributing session a write token for the branch's repository (the
/// target, or a fork in the host's `forkNamespace`). The first contributing session of a run
/// decides direct or fork for each repository and records the contribution.
pub async fn session_credentials(
    state: &Arc<AppState>,
    run: &str,
    factory: &str,
    packet: &Value,
    local_runner: bool,
) -> Result<SessionGit, String> {
    let mut out = SessionGit::default();
    if packet["grounding"] == true {
        return Ok(out);
    }
    let mode = packet
        .pointer("/contribute/mode")
        .and_then(Value::as_str)
        .unwrap_or("none")
        .to_string();
    let branch = packet
        .pointer("/contribute/branch")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let repos: Vec<Value> = packet
        .get("repositories")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let secrets = state_secrets(state);
    let mut refused: Vec<String> = Vec::new();
    for r in repos {
        let s = |k: &str| r.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let host_name = r
            .get("host")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| hosts::host_for_forge(&s("codeForge")));
        let target = RepoId {
            host: host_name.clone(),
            owner: s("owner"),
            name: s("name"),
        };
        let host = {
            let db = state.db();
            host_of(db.conn_ref(), &host_name)
        };
        // Local login is for checkout only. Keep the existing refusal below for
        // contributions, even when a read credential is available.
        if local_runner
            && let Some(h) = &host
            && !h.can_write()
            && h.host == "github.com"
            && h.kind() == "github"
        {
            let url = format!("https://github.com/{}/{}.git", target.owner, target.name);
            if h.clone_url(&target.owner, &target.name) == url
                && r.get("cloneUrl").is_none_or(|u| u == &url)
                && let Some(token) = state.local_github_token()
            {
                out.credentials.push(json!({
                    "host": host_name, "owner": target.owner, "name": target.name,
                    "path": s("path"), "cloneUrl": url,
                    "read": { "username": h.git_username(None), "token": token, "method": "localLogin" }
                }));
            }
        }
        let Some(host) = host.filter(Host::can_write) else {
            if mode != "none" {
                // This repository is cloned read-only; the session fails only when it can push
                // to none of its repositories.
                refused.push(format!(
                    "code host {host_name} has no credential, so Forge cannot push to {}; add one with putCodeHost",
                    target.path()
                ));
            }
            continue;
        };
        let api = Api {
            http: http(),
            host: &host,
            secrets: secrets.as_ref(),
        };
        let mut entry = json!({
            "host": host_name,
            "owner": target.owner,
            "name": target.name,
            "path": s("path"),
            "cloneUrl": host.clone_url(&target.owner, &target.name),
        });
        if mode == "none" {
            if let Some(m) = api.session_token(&target, Access::Read).await? {
                entry["read"] = cred_json(&m);
                out.credentials.push(entry);
            }
            continue;
        }
        let d = decide(state, &api, run, factory, &r, &target, &branch).await?;
        let access = if mode == "agent" { Access::Agent } else { Access::Write };
        let push = api.push_token(&d.head, access).await?.ok_or_else(|| {
            format!(
                "code host {host_name} has no credential that can write to {}",
                d.head.path()
            )
        })?;
        if d.mode == "direct" {
            entry["read"] = cred_json(&push);
        } else if let Some(m) = api.session_token(&target, Access::Read).await.ok().flatten() {
            entry["read"] = cred_json(&m);
        }
        let mut p = cred_json(&push);
        p["owner"] = json!(d.head.owner);
        p["name"] = json!(d.head.name);
        p["url"] = json!(host.clone_url(&d.head.owner, &d.head.name));
        p["branch"] = json!(branch);
        p["base"] = json!(d.base);
        p["mode"] = json!(d.mode);
        entry["push"] = p;
        if mode == "agent" && !out.secrets.contains_key("FORGE_GIT_TOKEN") {
            out.secrets.insert("FORGE_GIT_TOKEN".into(), push.token.clone());
            if host.kind() == "github" {
                out.secrets.insert("GITHUB_TOKEN".into(), push.token.clone());
            }
        }
        out.credentials.push(entry);
    }
    if mode != "none" && !out.credentials.iter().any(|c| c.get("push").is_some()) {
        return Err(if refused.is_empty() {
            "the session contributes, but the run has no repository to push to".into()
        } else {
            refused.join("; ")
        });
    }
    Ok(out)
}

fn cred_json(m: &codehost::Minted) -> Value {
    let mut v = json!({ "username": m.username, "token": m.token, "method": m.method });
    if let Some(e) = &m.expires_at {
        v["expiresAt"] = json!(e);
    }
    v
}

fn state_secrets(state: &Arc<AppState>) -> crate::server::SecretSource {
    let s = state.clone();
    Arc::new(move |n: &str| s.secret(n))
}

/// Direct or fork for one repository of a run, decided once and kept on the contribution.
async fn decide(
    state: &Arc<AppState>,
    api: &Api<'_>,
    run: &str,
    factory: &str,
    r: &Value,
    target: &RepoId,
    branch: &str,
) -> Result<Decided, String> {
    let key = (run.to_string(), target.clone());
    let k2 = key.clone();
    let existing = db(state, move |tx, _| {
        Ok(tx
            .query_row(
                "SELECT mode, head_owner, base FROM contributions WHERE run_id = ?1 AND host = ?2 AND owner = ?3 AND name = ?4",
                params![k2.0, k2.1.host, k2.1.owner, k2.1.name],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<String>>(2)?)),
            )
            .optional()?)
    })
    .await?;
    if let Some((mode, head_owner, base)) = existing {
        let head = RepoId {
            host: target.host.clone(),
            owner: head_owner.unwrap_or_else(|| target.owner.clone()),
            name: target.name.clone(),
        };
        return Ok(Decided {
            mode,
            head,
            base: base.unwrap_or_else(|| "main".into()),
        });
    }
    // A project may opt out of Forge with `.forge/contribute.yaml`.
    if let Ok(Some(text)) = api.read_file(target, ".forge/contribute.yaml").await
        && opts_out(&text)
    {
        return Err(format!(
            "{} opts out of contributions: its .forge/contribute.yaml says `contributions: none`",
            target.path()
        ));
    }
    let (default_branch, can_write) = api.repo(target).await?;
    let write = match r.get("write").and_then(Value::as_str) {
        Some("direct") => WriteMode::Direct,
        Some("fork") => WriteMode::Fork,
        _ => WriteMode::Auto,
    };
    let has_ns = api.host.spec.fork_namespace.is_some();
    let (mode, why) = match write {
        WriteMode::Direct if can_write => ("direct", "repositoryPolicy.write is direct".to_string()),
        WriteMode::Direct => {
            return Err(format!(
                "repositoryPolicy.write is direct, but code host {}'s credential cannot write to {}",
                api.host.host,
                target.path()
            ));
        }
        WriteMode::Fork => ("fork", "repositoryPolicy.write is fork".to_string()),
        WriteMode::Auto if can_write => ("direct", "Forge's credential can write to the repository".to_string()),
        WriteMode::Auto if has_ns => (
            "fork",
            "Forge's credential cannot write to the repository, so it forks".to_string(),
        ),
        WriteMode::Auto => {
            return Err(format!(
                "code host {}'s credential cannot write to {}, and the host has no forkNamespace to fork into",
                api.host.host,
                target.path()
            ));
        }
    };
    let head = if mode == "fork" {
        if api.host.spec.kind == "git" {
            return Err(format!(
                "{} would need a fork, and a `git` host has none",
                target.path()
            ));
        }
        api.ensure_fork(target).await?
    } else {
        target.clone()
    };
    let base = r
        .get("base")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or(default_branch);
    let (run, factory, branch) = (run.to_string(), factory.to_string(), branch.to_string());
    let (mode_s, head_owner, base_s) = (mode.to_string(), head.owner.clone(), base.clone());
    let t = target.clone();
    db(state, move |tx, env| {
        tx.execute(
            "INSERT OR IGNORE INTO contributions (id, factory_id, run_id, host, owner, name, mode, mode_reason, head_owner,
                                                 branch, base, state, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 'preparing', ?12, ?12)",
            params![
                runs::new_id("ctb"),
                factory,
                run,
                t.host,
                t.owner,
                t.name,
                mode_s,
                why,
                head_owner,
                branch,
                base_s,
                env.now
            ],
        )?;
        Ok(())
    })
    .await?;
    Ok(Decided {
        mode: mode.to_string(),
        head,
        base,
    })
}

/// Whether `.forge/contribute.yaml` says `contributions: none`.
pub fn opts_out(text: &str) -> bool {
    crate::yaml::parse_document(text)
        .ok()
        .and_then(|d| d.value.get("contributions").and_then(Value::as_str).map(str::to_string))
        .is_some_and(|v| v == "none")
}

// ---- pull requests ------------------------------------------------------------------------

struct Row {
    id: String,
    factory: String,
    run: String,
    target: RepoId,
    head: RepoId,
    mode: String,
    branch: String,
    base: String,
    title: String,
    body: String,
    options: Value,
    pr_number: Option<i64>,
    state: String,
    branch_deleted: bool,
}

fn load_rows(conn: &Connection, filter: &str, args: &[&dyn rusqlite::ToSql]) -> rusqlite::Result<Vec<Row>> {
    let mut st = conn.prepare(&format!(
        "SELECT id, factory_id, run_id, host, owner, name, mode, head_owner, branch, base, pr_title, pr_body,
                pr_options, pr_number, state, branch_deleted
         FROM contributions WHERE {filter}"
    ))?;
    st.query_map(args, |r| {
        let (host, owner, name): (String, String, String) = (r.get(3)?, r.get(4)?, r.get(5)?);
        let head_owner: Option<String> = r.get(7)?;
        Ok(Row {
            id: r.get(0)?,
            factory: r.get(1)?,
            run: r.get(2)?,
            head: RepoId {
                host: host.clone(),
                owner: head_owner.unwrap_or_else(|| owner.clone()),
                name: name.clone(),
            },
            target: RepoId { host, owner, name },
            mode: r.get(6)?,
            branch: r.get(8)?,
            base: r.get::<_, Option<String>>(9)?.unwrap_or_else(|| "main".into()),
            title: r.get::<_, Option<String>>(10)?.unwrap_or_default(),
            body: r.get::<_, Option<String>>(11)?.unwrap_or_default(),
            options: r
                .get::<_, Option<String>>(12)?
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or(json!({})),
            pr_number: r.get(13)?,
            state: r.get(14)?,
            branch_deleted: r.get::<_, i64>(15)? != 0,
        })
    })?
    .collect()
}

fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

/// Opens or updates the pull requests that wait: those of `run`, or every one due a retry.
pub async fn open_pending(state: &Arc<AppState>, run: Option<String>) {
    let rows = {
        let now = state.now();
        let db = state.db();
        let c = db.conn_ref();
        match &run {
            Some(r) => load_rows(c, "pr_wanted = 1 AND head_commit IS NOT NULL AND run_id = ?1", &[r]),
            None => load_rows(
                c,
                "pr_wanted = 1 AND head_commit IS NOT NULL AND (checked_at IS NULL OR checked_at < ?1)",
                &[&(now - RETRY_MS)],
            ),
        }
        .unwrap_or_default()
    };
    for row in rows {
        open_one(state, row).await;
    }
}

async fn open_one(state: &Arc<AppState>, row: Row) {
    let host = {
        let db = state.db();
        host_of(db.conn_ref(), &row.target.host)
    };
    let id = row.id.clone();
    let set = |detail: Option<String>, done: bool| {
        let id = id.clone();
        async move {
            let _ = db(state, move |tx, env| {
                tx.execute(
                    "UPDATE contributions SET detail = ?2, pr_wanted = CASE WHEN ?3 THEN 0 ELSE pr_wanted END,
                                              checked_at = ?4, updated_at = ?4 WHERE id = ?1",
                    params![id, detail, done, env.now],
                )?;
                Ok(())
            })
            .await;
        }
    };
    let Some(host) = host else {
        set(
            Some(format!("code host {} is not registered any more", row.target.host)),
            false,
        )
        .await;
        return;
    };
    if !host.has_pull_requests() {
        set(
            Some("a `git` host has no pull request API; the contribution ends at the pushed branch".into()),
            true,
        )
        .await;
        return;
    }
    let secrets = state_secrets(state);
    let api = Api {
        http: http(),
        host: &host,
        secrets: secrets.as_ref(),
    };
    let link = format!(
        "{}/console/#/factories/{}/runs/{}",
        state.config.api, row.factory, row.run
    );
    let body = format!(
        "{}\n\n---\nOpened by Forge for run [`{}`]({link}). A person reviews and merges; Forge never merges.",
        row.body.trim(),
        row.run
    );
    let res = api
        .open_or_update(
            &row.target,
            &row.head,
            &row.branch,
            &row.base,
            &row.title,
            &body,
            row.options.get("draft").and_then(Value::as_bool).unwrap_or(false),
            &strings(row.options.get("labels")),
            &strings(row.options.get("reviewers")),
        )
        .await;
    match res {
        Ok((pr, _created)) => {
            let (id, run) = (row.id.clone(), row.run.clone());
            let _ = db(state, move |tx, env| {
                tx.execute(
                    "UPDATE contributions SET pr_number = ?2, pr_url = ?3, pr_wanted = 0, detail = NULL,
                            state = CASE WHEN state IN ('merged', 'closed') THEN state ELSE ?4 END,
                            checked_at = ?5, updated_at = ?5 WHERE id = ?1",
                    params![
                        id,
                        pr.number,
                        pr.url,
                        if pr.state == "open" { "open" } else { pr.state.as_str() },
                        env.now
                    ],
                )?;
                tx.execute(
                    "UPDATE runs SET pull_request = COALESCE(pull_request, ?2) WHERE id = ?1",
                    params![run, pr.url],
                )?;
                Ok(())
            })
            .await;
        }
        Err(PrError::NoCommits) => {
            set(
                Some(format!(
                    "{} has no commits ahead of {}, so no pull request was opened",
                    row.branch, row.base
                )),
                true,
            )
            .await;
        }
        Err(PrError::Failed(e)) => set(Some(e), false).await,
    }
}

// ---- following pull requests --------------------------------------------------------------

/// Moves a contribution to a pull request's state, and deletes its branch once merged or
/// closed. Returns whether a contribution changed.
async fn apply(state: &Arc<AppState>, row: &Row, new_state: &str) -> bool {
    let (id, ns) = (row.id.clone(), new_state.to_string());
    let changed = db(state, move |tx, env| {
        Ok(tx.execute(
            "UPDATE contributions SET state = ?2, checked_at = ?3, updated_at = CASE WHEN state = ?2 THEN updated_at ELSE ?3 END
             WHERE id = ?1",
            params![id, ns, env.now],
        )? > 0)
    })
    .await
    .unwrap_or(false);
    if matches!(new_state, "merged" | "closed") && !row.branch_deleted {
        delete_branch(state, row).await;
    }
    changed && row.state != new_state
}

async fn delete_branch(state: &Arc<AppState>, row: &Row) {
    // Only Forge's own branch, never the base.
    if row.branch == row.base {
        return;
    }
    let host = {
        let db = state.db();
        host_of(db.conn_ref(), &row.target.host)
    };
    let Some(host) = host else { return };
    let secrets = state_secrets(state);
    let api = Api {
        http: http(),
        host: &host,
        secrets: secrets.as_ref(),
    };
    let res = api.delete_branch(&row.head, &row.branch).await;
    let id = row.id.clone();
    let _ = db(state, move |tx, _| {
        match res {
            Ok(()) => tx.execute("UPDATE contributions SET branch_deleted = 1 WHERE id = ?1", [&id])?,
            Err(e) => tx.execute(
                "UPDATE contributions SET detail = ?2 WHERE id = ?1",
                params![id, format!("the branch was not deleted: {e}")],
            )?,
        };
        Ok(())
    })
    .await;
}

/// Polls open pull requests that have not been looked at for [`POLL_MS`], retries pull
/// requests that failed to open, and does the same for published factory changes.
pub async fn sweep(state: &Arc<AppState>) {
    open_pending(state, None).await;
    let rows = {
        let now = state.now();
        let db = state.db();
        load_rows(
            db.conn_ref(),
            "state IN ('open', 'changes_requested') AND pr_number IS NOT NULL AND (checked_at IS NULL OR checked_at < ?1)",
            &[&(now - POLL_MS)],
        )
        .unwrap_or_default()
    };
    for row in rows {
        refresh(state, &row).await;
    }
    crate::changes::sweep(state).await;
}

async fn refresh(state: &Arc<AppState>, row: &Row) {
    let host = {
        let db = state.db();
        host_of(db.conn_ref(), &row.target.host)
    };
    let Some(host) = host else { return };
    let secrets = state_secrets(state);
    let api = Api {
        http: http(),
        host: &host,
        secrets: secrets.as_ref(),
    };
    let Some(n) = row.pr_number else { return };
    match api.pull_request(&row.target, n, row.mode == "fork").await {
        Ok(pr) => {
            let st = if pr.state == "open" && pr.changes_requested {
                "changes_requested"
            } else {
                pr.state.as_str()
            };
            apply(state, row, st).await;
        }
        Err(e) => {
            let id = row.id.clone();
            let _ = db(state, move |tx, env| {
                tx.execute(
                    "UPDATE contributions SET detail = ?2, checked_at = ?3 WHERE id = ?1",
                    params![id, e, env.now],
                )?;
                Ok(())
            })
            .await;
        }
    }
}

/// Follows a GitHub `pull_request` or `pull_request_review` delivery. Returns what it changed,
/// for the delivery's detail, or `None` when it names no contribution.
pub async fn on_github_event(state: &Arc<AppState>, event: &str, payload: &Value) -> Option<String> {
    let (kind, action) = event.split_once('.')?;
    if !matches!(kind, "pull_request" | "pull_request_review") {
        return None;
    }
    let url = payload.pointer("/repository/html_url").and_then(Value::as_str)?;
    let repo = hosts::parse_url(url).ok()?;
    let number = payload.pointer("/pull_request/number").and_then(Value::as_i64)?;
    let rows = {
        let db = state.db();
        let n = number;
        load_rows(
            db.conn_ref(),
            "host = ?1 AND owner = ?2 AND name = ?3 AND pr_number = ?4",
            &[&repo.host, &repo.owner, &repo.name, &n],
        )
        .unwrap_or_default()
    };
    let merged = payload
        .pointer("/pull_request/merged")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let review = payload
        .pointer("/review/state")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    let new_state = match (kind, action) {
        ("pull_request", "closed") if merged => "merged",
        ("pull_request", "closed") => "closed",
        ("pull_request", "reopened") => "open",
        ("pull_request_review", "submitted") if review == "changes_requested" => "changes_requested",
        ("pull_request_review", "submitted") if review == "approved" => "open",
        _ if rows.is_empty() => return None,
        _ => {
            return Some(format!(
                "pull request #{number} is a Forge contribution; nothing changed"
            ));
        }
    };
    if rows.is_empty() {
        return crate::changes::on_github_event(state, &repo, number, new_state).await;
    }
    let mut ids = Vec::new();
    for row in &rows {
        apply(state, row, new_state).await;
        ids.push(row.id.clone());
    }
    Some(format!("contribution {} is now {new_state}", ids.join(", ")))
}
