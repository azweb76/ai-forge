//! Handlers for the fleet console (phase 11): fleet status, lists across factories, factory
//! settings views (executors, secrets, intake), runner endpoints and tokens, scores, file delete,
//! and links to other forges.

use crate::api_runs::{body, caller, json_ok, query, segment, tx};
use crate::audit::{parse_limit, parse_since};
use crate::db::{FACTORY_COLS, FactoryRow, factory_row};
use crate::factory_write;
use crate::fleet;
use crate::runs::{self, EngineError};
use crate::server::{AppState, Caller, Origin, factory_ctx, problem};
use crate::{api_doc, git, tokens, validate};
use axum::extract::Request;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

/// How long a factory's status is reused.
pub const STATUS_TTL_MS: i64 = 5000;

/// The factories the caller sees, not removed, by id.
pub(crate) async fn visible_factories(state: &Arc<AppState>, c: &Caller) -> Result<Vec<FactoryRow>, Response> {
    let c = c.clone();
    tx(state, move |tx, _| {
        let mut st = tx.prepare(&format!(
            "SELECT {FACTORY_COLS} FROM factories WHERE removed_at IS NULL ORDER BY id"
        ))?;
        let rows: Vec<FactoryRow> = st.query_map([], factory_row)?.collect::<Result<_, _>>()?;
        Ok(rows.into_iter().filter(|f| c.sees(&f.id)).collect())
    })
    .await
}

/// One factory's status and "needs a person" items, from the cache when it is fresh.
pub(crate) async fn status_of(state: &Arc<AppState>, row: &FactoryRow) -> Result<(Value, Vec<Value>), Response> {
    if let Some(hit) = state.cached_status(&row.id, STATUS_TTL_MS) {
        return Ok(hit);
    }
    let root = PathBuf::from(&row.source);
    let (checked, git) = tokio::task::spawn_blocking(move || {
        if root.is_dir() {
            (Some(validate::check(&root)), git::status(&root))
        } else {
            (None, None)
        }
    })
    .await
    .map_err(|e| {
        tracing::error!("status task: {e}");
        problem(StatusCode::INTERNAL_SERVER_ERROR, "the status failed", json!({}))
    })?;
    let row2 = row.clone();
    let st = state.clone();
    let out = tx(state, move |tx, env| {
        let refusals = st.refusals();
        let is_set = |n: &str| st.secret(n).is_some();
        fleet::status(
            tx,
            &fleet::Inputs {
                row: &row2,
                checked: checked.as_ref(),
                git: git.as_ref(),
                refusals: &refusals,
                is_set: &is_set,
                now: env.now,
            },
        )
    })
    .await?;
    state.cache_status(&row.id, &out.0, &out.1);
    Ok(out)
}

fn forge_json(state: &AppState) -> Value {
    json!({
        "name": state.config.forge_name(),
        "api": state.config.api,
        "version": env!("CARGO_PKG_VERSION"),
        "serverPhase": api_doc::SERVER_PHASE,
        "builtPhases": api_doc::BUILT_PHASES,
    })
}

/// `getFleet`: one status per factory the token sees, the forge strip, and "needs a person".
pub async fn get_fleet(state: Arc<AppState>, req: Request) -> Response {
    let c = caller(&req);
    let rows = match visible_factories(&state, &c).await {
        Ok(r) => r,
        Err(r) => return r,
    };
    let mut statuses = Vec::new();
    let mut needs = Vec::new();
    for row in &rows {
        match status_of(&state, row).await {
            Ok((s, n)) => {
                statuses.push(s);
                needs.extend(n);
            }
            Err(r) => return r,
        }
    }
    fleet::sort(&mut statuses);
    needs.sort_by(|a, b| b["at"].as_str().cmp(&a["at"].as_str()));
    needs.truncate(100);
    let ids: Vec<String> = rows.iter().map(|r| r.id.clone()).collect();
    let admin = c.is_admin();
    let strip = tx(&state, move |tx, env| {
        let mut online = 0;
        let mut st = tx.prepare("SELECT names, last_seen_at FROM runner_machines")?;
        for row in st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
            let (names, seen) = row?;
            let mine = crate::api_runs::machine_endpoints(&names)
                .iter()
                .any(|(f, _)| ids.contains(f));
            if mine && env.now - seen <= fleet::ONLINE_MS {
                online += 1;
            }
        }
        let leases: i64 = tx.query_row(
            "SELECT COUNT(*) FROM sessions WHERE status IN ('preparing', 'running')
               AND factory_id IN (SELECT value FROM json_each(?1))",
            [json!(ids).to_string()],
            |r| r.get(0),
        )?;
        let mut v = json!({ "factories": ids.len(), "machinesOnline": online, "leases": leases });
        if admin {
            let ops: i64 = tx.query_row(
                "SELECT COUNT(*) FROM operator_tokens WHERE revoked_at IS NULL",
                [],
                |r| r.get(0),
            )?;
            let shared: i64 = tx.query_row(
                "SELECT COUNT(*) FROM runner_tokens WHERE revoked_at IS NULL AND kind = 'shared'",
                [],
                |r| r.get(0),
            )?;
            v["operatorTokens"] = json!(ops);
            v["sharedRunnerTokens"] = json!(shared);
        }
        Ok(v)
    })
    .await;
    let strip = match strip {
        Ok(s) => s,
        Err(r) => return r,
    };
    json_ok(json!({
        "forge": forge_json(&state),
        "admin": admin,
        "strip": strip,
        "factories": statuses,
        "needs": needs,
    }))
}

/// `getFactoryStatus`: the fleet row for one factory, with seven days of series and its own
/// "needs a person" list.
pub async fn get_factory_status(state: Arc<AppState>, req: Request) -> Response {
    let id = factory_ctx(&req).id;
    let row = {
        let st = state.clone();
        let id2 = id.clone();
        match tokio::task::spawn_blocking(move || st.db().factory(&id2)).await {
            Ok(Ok(Some(r))) => r,
            _ => return problem(StatusCode::NOT_FOUND, format!("no factory `{id}`"), json!({})),
        }
    };
    let (mut status, needs) = match status_of(&state, &row).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    let series = match tx(&state, move |tx, env| fleet::series(tx, &id, env.now)).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    status["series"] = series;
    status["needs"] = json!(needs);
    status["forge"] = forge_json(&state);
    json_ok(status)
}

// ---- runs across factories ----------------------------------------------------------------------

/// A page of runs. `cursor` is `<created_at>.<rowid>` of the last run of the previous page.
pub(crate) struct RunQuery {
    pub factories: Vec<String>,
    pub statuses: Vec<String>,
    pub since: i64,
    pub cursor: Option<(i64, i64)>,
    pub limit: i64,
}

impl RunQuery {
    pub fn from_request(req: &Request, factories: Vec<String>) -> Result<RunQuery, Response> {
        const STATUSES: [&str; 5] = ["running", "gated", "done", "failed", "cancelled"];
        let statuses: Vec<String> = query(req, "status")
            .map(|s| {
                s.replace("%2C", ",")
                    .split(',')
                    .filter(|x| !x.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        if let Some(bad) = statuses.iter().find(|s| !STATUSES.contains(&s.as_str())) {
            return Err(problem(
                StatusCode::BAD_REQUEST,
                format!("`{bad}` is not a run status; use {}", STATUSES.join(", ")),
                json!({}),
            ));
        }
        let since = match query(req, "since").filter(|v| !v.is_empty()) {
            Some(v) => parse_since(&v)
                .ok_or_else(|| problem(StatusCode::BAD_REQUEST, "since must be an RFC 3339 time", json!({})))?,
            None => 0,
        };
        let cursor = match query(req, "cursor").filter(|v| !v.is_empty()) {
            Some(v) => Some(
                v.split_once('.')
                    .and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))
                    .ok_or_else(|| problem(StatusCode::BAD_REQUEST, "cursor is not one this server gave", json!({})))?,
            ),
            None => None,
        };
        Ok(RunQuery {
            factories,
            statuses,
            since,
            cursor,
            limit: parse_limit(req, 100, 500),
        })
    }
}

/// The open gates of a gated run.
fn open_gates(tx: &rusqlite::Connection, run: &str) -> Result<Vec<Value>, EngineError> {
    let mut st = tx.prepare(
        "SELECT g.name, v.stage, g.prompt, g.opened_at FROM gates g JOIN stage_visits v ON v.id = g.visit_id
         WHERE v.run_id = ?1 AND v.status = 'gated' AND g.answer IS NULL ORDER BY g.position",
    )?;
    let rows = st
        .query_map([run], |r| {
            Ok(json!({
                "gate": r.get::<_, String>(0)?,
                "stage": r.get::<_, String>(1)?,
                "prompt": r.get::<_, String>(2)?,
                "openedAt": runs::time(r.get(3)?),
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub(crate) fn runs_page(tx: &rusqlite::Connection, q: &RunQuery) -> Result<Value, EngineError> {
    let (c_at, c_row) = q.cursor.unwrap_or((i64::MAX, i64::MAX));
    let mut st = tx.prepare(
        "SELECT id, created_at, rowid FROM runs
         WHERE factory_id IN (SELECT value FROM json_each(?1))
           AND (?2 = '[]' OR status IN (SELECT value FROM json_each(?2)))
           AND created_at >= ?3
           AND (created_at < ?4 OR (created_at = ?4 AND rowid < ?5))
         ORDER BY created_at DESC, rowid DESC LIMIT ?6",
    )?;
    let rows: Vec<(String, i64, i64)> = st
        .query_map(
            params![
                json!(q.factories).to_string(),
                json!(q.statuses).to_string(),
                q.since,
                c_at,
                c_row,
                q.limit + 1
            ],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?
        .collect::<Result<_, _>>()?;
    let more = rows.len() as i64 > q.limit;
    let mut out = Vec::new();
    let mut last = None;
    for (id, at, rowid) in rows.into_iter().take(q.limit as usize) {
        let mut m = runs::summary(tx, &id)?;
        if m.get("status").and_then(Value::as_str) == Some("gated") {
            m.insert("openGates".into(), json!(open_gates(tx, &id)?));
        }
        out.push(Value::Object(m));
        last = Some((at, rowid));
    }
    let mut v = json!({ "runs": out });
    if more && let Some((at, rowid)) = last {
        v["nextCursor"] = json!(format!("{at}.{rowid}"));
    }
    Ok(v)
}

/// The factories a fleet list covers: every one the caller sees, or the one `factory` names.
fn fleet_scope(
    state: &Arc<AppState>,
    req: &Request,
) -> impl std::future::Future<Output = Result<Vec<String>, Response>> + Send + use<> {
    let c = caller(req);
    let only = query(req, "factory").filter(|f| !f.is_empty());
    let state = state.clone();
    async move { scope_of(&state, c, only).await }
}

async fn scope_of(state: &Arc<AppState>, c: Caller, only: Option<String>) -> Result<Vec<String>, Response> {
    let rows = visible_factories(state, &c).await?;
    let mut ids: Vec<String> = rows.into_iter().map(|r| r.id).collect();
    if let Some(f) = only {
        if !ids.contains(&f) {
            return Err(problem(StatusCode::NOT_FOUND, format!("no factory `{f}`"), json!({})));
        }
        ids = vec![f];
    }
    Ok(ids)
}

/// `listFleetRuns`: runs across the token's factories, newest first, paged.
pub async fn list_fleet_runs(state: Arc<AppState>, req: Request) -> Response {
    let ids = match fleet_scope(&state, &req).await {
        Ok(i) => i,
        Err(r) => return r,
    };
    let q = match RunQuery::from_request(&req, ids) {
        Ok(q) => q,
        Err(r) => return r,
    };
    match tx(&state, move |tx, _| runs_page(tx, &q)).await {
        Ok(v) => json_ok(v),
        Err(r) => r,
    }
}

/// `listFleetDeliveries`: deliveries across the token's factories, newest first, paged by
/// `<received_at>.<rowid>`.
pub async fn list_fleet_deliveries(state: Arc<AppState>, req: Request) -> Response {
    let ids = match fleet_scope(&state, &req).await {
        Ok(i) => i,
        Err(r) => return r,
    };
    let source = query(&req, "source").filter(|s| !s.is_empty());
    let status = query(&req, "status").filter(|s| !s.is_empty());
    let limit = parse_limit(&req, 100, 500);
    let cursor: (i64, i64) = query(&req, "cursor")
        .and_then(|v| {
            let (a, b) = v.split_once('.')?;
            Some((a.parse().ok()?, b.parse().ok()?))
        })
        .unwrap_or((i64::MAX, i64::MAX));
    let res = tx(&state, move |tx, _| {
        let mut st = tx.prepare(&format!(
            "SELECT {}, received_at, rowid FROM webhook_deliveries
             WHERE factory_id IN (SELECT value FROM json_each(?1)) AND (?2 IS NULL OR source = ?2)
               AND (?3 IS NULL OR status = ?3)
               AND (received_at < ?4 OR (received_at = ?4 AND rowid < ?5))
             ORDER BY received_at DESC, rowid DESC LIMIT ?6",
            crate::api_intake::DELIVERY_COLS
        ))?;
        let rows: Vec<(Value, i64, i64)> = st
            .query_map(
                params![json!(ids).to_string(), source, status, cursor.0, cursor.1, limit + 1],
                |r| Ok((crate::api_intake::delivery_view(r, false)?, r.get(13)?, r.get(14)?)),
            )?
            .collect::<Result<_, _>>()?;
        let more = rows.len() as i64 > limit;
        let rows: Vec<_> = rows.into_iter().take(limit as usize).collect();
        let mut v = json!({ "deliveries": rows.iter().map(|r| r.0.clone()).collect::<Vec<_>>() });
        if more && let Some((_, at, rowid)) = rows.last() {
            v["nextCursor"] = json!(format!("{at}.{rowid}"));
        }
        Ok(v)
    })
    .await;
    match res {
        Ok(v) => json_ok(v),
        Err(r) => r,
    }
}

// ---- sessions -----------------------------------------------------------------------------------

fn sessions_in(tx: &rusqlite::Connection, ids: &[String], states: &[String], now: i64) -> Result<Value, EngineError> {
    let mut st = tx.prepare(
        "SELECT s.id, s.run_id, s.factory_id, s.kind, COALESCE(s.runner, 'host'), s.status, s.attempt,
                s.created_at, s.claimed_at, m.machine, s.error, v.stage, v.worker
         FROM sessions s LEFT JOIN stage_visits v ON v.id = s.visit_id
         LEFT JOIN runner_machines m ON m.id = s.machine_id
         JOIN runs r ON r.id = s.run_id
         WHERE s.factory_id IN (SELECT value FROM json_each(?1)) AND s.status IN (SELECT value FROM json_each(?2))
           AND (s.status != 'ready' OR r.status = 'running' OR (s.kind = 'scorer' AND r.status IN ('gated', 'done')))
         ORDER BY s.created_at, s.rowid LIMIT 500",
    )?;
    let rows = st
        .query_map(params![json!(ids).to_string(), json!(states).to_string()], |r| {
            let mut m = Map::new();
            m.insert("id".into(), json!(r.get::<_, String>(0)?));
            m.insert("run".into(), json!(r.get::<_, String>(1)?));
            m.insert(
                "factory".into(),
                json!(r.get::<_, Option<String>>(2)?.unwrap_or_default()),
            );
            m.insert("kind".into(), json!(r.get::<_, String>(3)?));
            m.insert("endpoint".into(), json!(r.get::<_, String>(4)?));
            m.insert("status".into(), json!(r.get::<_, String>(5)?));
            m.insert("attempt".into(), json!(r.get::<_, i64>(6)?));
            let created: i64 = r.get(7)?;
            let claimed: Option<i64> = r.get(8)?;
            m.insert("createdAt".into(), json!(runs::time(created)));
            runs::put(&mut m, "claimedAt", runs::opt_time(claimed));
            m.insert(
                "waitSeconds".into(),
                json!((claimed.unwrap_or(now) - created).max(0) / 1000),
            );
            runs::put(&mut m, "machine", r.get::<_, Option<String>>(9)?);
            runs::put(&mut m, "error", r.get::<_, Option<String>>(10)?);
            runs::put(&mut m, "stage", r.get::<_, Option<String>>(11)?);
            runs::put(&mut m, "worker", r.get::<_, Option<String>>(12)?);
            Ok(Value::Object(m))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(json!({ "sessions": rows }))
}

fn session_states(req: &Request) -> Result<Vec<String>, Response> {
    const STATES: [&str; 3] = ["ready", "preparing", "running"];
    let states: Vec<String> = query(req, "state")
        .map(|s| {
            s.replace("%2C", ",")
                .split(',')
                .filter(|x| !x.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_else(|| STATES.iter().map(|s| s.to_string()).collect());
    if let Some(bad) = states.iter().find(|s| !STATES.contains(&s.as_str())) {
        return Err(problem(
            StatusCode::BAD_REQUEST,
            format!(
                "`{bad}` is not a session state this list shows; use {}",
                STATES.join(", ")
            ),
            json!({}),
        ));
    }
    Ok(states)
}

/// `listSessions`: one factory's ready, preparing and running sessions. No packet, no secrets.
pub async fn list_sessions(state: Arc<AppState>, req: Request) -> Response {
    let id = factory_ctx(&req).id;
    let states = match session_states(&req) {
        Ok(s) => s,
        Err(r) => return r,
    };
    match tx(&state, move |tx, env| sessions_in(tx, &[id], &states, env.now)).await {
        Ok(v) => json_ok(v),
        Err(r) => r,
    }
}

/// `listFleetSessions`: `listSessions` across the token's factories.
pub async fn list_fleet_sessions(state: Arc<AppState>, req: Request) -> Response {
    let ids = match fleet_scope(&state, &req).await {
        Ok(i) => i,
        Err(r) => return r,
    };
    let states = match session_states(&req) {
        Ok(s) => s,
        Err(r) => return r,
    };
    match tx(&state, move |tx, env| sessions_in(tx, &ids, &states, env.now)).await {
        Ok(v) => json_ok(v),
        Err(r) => r,
    }
}

// ---- factory files ------------------------------------------------------------------------------

/// `deleteFactoryResource`: deletes one spec file after validating the tree without it.
pub async fn delete_factory_resource(state: Arc<AppState>, req: Request) -> Response {
    let ctx = factory_ctx(&req);
    let resource = segment(&req, 4);
    let if_match = crate::api_factory::header_text(&req, header::IF_MATCH);
    let st = state.clone();
    let name = resource.clone();
    let res = tokio::task::spawn_blocking(move || {
        let _one_writer = st.factory_write_lock();
        factory_write::delete(&ctx.root, &name, if_match.as_deref())
    })
    .await;
    state.forget_status(&factory_ctx(&req).id);
    match res {
        Ok(Ok(d)) => json_ok(json!({
            "resource": d.resource,
            "file": d.file,
            "report": {
                "valid": d.report.valid,
                "errors": d.report.errors,
                "warnings": d.report.warnings,
                "notes": d.report.notes,
                "diagnostics": d.report.diagnostics,
            },
        })),
        Ok(Err(e)) => crate::api_factory::write_error(&resource, e),
        Err(e) => {
            tracing::error!("deleteFactoryResource task: {e}");
            problem(
                StatusCode::INTERNAL_SERVER_ERROR,
                "the delete failed unexpectedly",
                json!({}),
            )
        }
    }
}

// ---- executors ----------------------------------------------------------------------------------

type ExecutorRow = (Vec<String>, String, i64);

fn executor_rows(
    tx: &rusqlite::Connection,
    factory: Option<&str>,
) -> Result<BTreeMap<String, ExecutorRow>, EngineError> {
    let mut st = tx.prepare(
        "SELECT harness, argv, updated_by, updated_at FROM executors WHERE ifnull(factory_id, '') = ifnull(?1, '')",
    )?;
    let rows = st
        .query_map([factory], |r| {
            let argv: String = r.get(1)?;
            Ok((
                r.get::<_, String>(0)?,
                (serde_json::from_str(&argv).unwrap_or_default(), r.get(2)?, r.get(3)?),
            ))
        })?
        .collect::<Result<BTreeMap<_, _>, _>>()?;
    Ok(rows)
}

fn row_json(r: &ExecutorRow) -> Value {
    json!({
        "argv": r.0,
        "updatedBy": r.1,
        "updatedAt": runs::time(r.2),
        "fromEnvironment": r.1 == crate::db::EXECUTORS_ENV,
    })
}

/// The harness types the factory's workers and scorers resolve to, with who uses each.
fn harnesses_in_use(c: &validate::Checked) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let Some(factory) = c.tree.factory_value() else {
        return out;
    };
    for w in &c.tree.workers {
        let Some(m) = &w.data else { continue };
        if let Ok(r) = crate::resolve::resolve(factory, &w.id, &m.front.value) {
            out.entry(r.executor().to_string())
                .or_default()
                .push(format!("worker {}", w.id));
        }
    }
    for s in &c.tree.scorers {
        out.entry(crate::resolve::DEFAULT_EXECUTOR.to_string())
            .or_default()
            .push(format!("scorer {}", s.id));
    }
    out
}

/// `listExecutors`: each harness in use or with a row, its effective argv and where it comes from.
pub async fn list_executors(state: Arc<AppState>, req: Request) -> Response {
    let ctx = factory_ctx(&req);
    let admin = caller(&req).is_admin();
    let root = ctx.root.clone();
    let checked = match crate::server::checked(root).await {
        Ok(c) => c,
        Err(r) => return r,
    };
    let used = harnesses_in_use(&checked);
    let res = tx(&state, move |tx, _| {
        let mine = executor_rows(tx, Some(&ctx.id))?;
        let defaults = executor_rows(tx, None)?;
        let names: BTreeSet<&String> = used.keys().chain(mine.keys()).collect();
        let mut out = Vec::new();
        for h in names {
            let mut v = json!({
                "harness": h,
                "usedBy": used.get(h).cloned().unwrap_or_default(),
            });
            let source = if let Some(r) = mine.get(h) {
                v["factoryRow"] = row_json(r);
                v["argv"] = json!(r.0);
                "factory"
            } else if let Some(r) = defaults.get(h) {
                v["argv"] = json!(r.0);
                "default"
            } else {
                "none"
            };
            if let Some(r) = defaults.get(h) {
                v["defaultRow"] = row_json(r);
            }
            v["source"] = json!(source);
            out.push(v);
        }
        let mut body = json!({ "executors": out });
        if admin {
            body["defaults"] = json!(
                defaults
                    .iter()
                    .map(|(h, r)| {
                        let mut v = row_json(r);
                        v["harness"] = json!(h);
                        v
                    })
                    .collect::<Vec<_>>()
            );
        }
        Ok(body)
    })
    .await;
    match res {
        Ok(v) => json_ok(v),
        Err(r) => r,
    }
}

/// `deleteExecutor`: removes the factory's own row, so the forge-wide default applies.
pub async fn delete_executor(state: Arc<AppState>, req: Request) -> Response {
    let factory = factory_ctx(&req).id;
    let harness = segment(&req, 4);
    let f2 = factory.clone();
    let res = tx(&state, move |tx, _| {
        let n = tx.execute(
            "DELETE FROM executors WHERE factory_id = ?1 AND harness = ?2",
            params![f2, harness],
        )?;
        if n == 0 {
            return Err(EngineError::NotFound(format!(
                "factory `{f2}` has no executor row for `{harness}`"
            )));
        }
        Ok(json!({ "factory": f2, "harness": harness }))
    })
    .await;
    state.forget_status(&factory);
    match res {
        Ok(v) => json_ok(v),
        Err(r) => r,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PutExecutor {
    argv: Vec<String>,
}

/// `putDefaultExecutor`: sets the forge-wide argv for a harness type. Admin.
pub async fn put_default_executor(state: Arc<AppState>, req: Request) -> Response {
    let Caller::Operator { hash, .. } = caller(&req) else {
        return problem(
            StatusCode::FORBIDDEN,
            "putDefaultExecutor takes the admin token",
            json!({}),
        );
    };
    let harness = segment(&req, 2);
    if !crate::api_factory::harness_name_ok(&harness) {
        return problem(
            StatusCode::BAD_REQUEST,
            format!("`{harness}` is not a harness type; use letters, digits, `.`, `_` and `-`, or `default`"),
            json!({}),
        );
    }
    let b: PutExecutor = match body(req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    if b.argv.first().is_none_or(|p| p.trim().is_empty())
        || b.argv.len() > 64
        || b.argv.iter().any(|a| a.len() > 4096 || a.contains('\0'))
    {
        return problem(
            StatusCode::BAD_REQUEST,
            "argv needs a program first, at most 64 elements, each at most 4096 characters with no NUL",
            json!({}),
        );
    }
    let by = crate::api_factory::operator_label(&hash);
    let st = state.clone();
    let res = tokio::task::spawn_blocking(move || {
        let now = st.now();
        st.db()
            .put_executor_at(None, &harness, &b.argv, &by, now)
            .map(|_| json!({ "harness": harness, "argv": b.argv, "updatedBy": by, "updatedAt": runs::time(now), "fromEnvironment": false }))
    })
    .await;
    match res {
        Ok(Ok(v)) => json_ok(v),
        _ => problem(StatusCode::INTERNAL_SERVER_ERROR, "the database failed", json!({})),
    }
}

// ---- secrets and intake -------------------------------------------------------------------------

/// `listFactorySecrets`: the secret names the factory's files reference and whether each is set.
pub async fn list_factory_secrets(state: Arc<AppState>, req: Request) -> Response {
    let ctx = factory_ctx(&req);
    let checked = match crate::server::checked(ctx.root.clone()).await {
        Ok(c) => c,
        Err(r) => return r,
    };
    let st = state.clone();
    json_ok(fleet::secrets_view(&checked.tree, &move |n: &str| {
        st.secret(n).is_some()
    }))
}

/// The header or scheme a provider's sender signs with.
fn provider_scheme(p: &str) -> &'static str {
    match p {
        "github" => "X-Hub-Signature-256 (HMAC-SHA256 of the body)",
        "slack" => "X-Slack-Signature and X-Slack-Request-Timestamp (Slack signing secret)",
        "linear" => "Linear-Signature (HMAC-SHA256 of the body)",
        "jira" => "X-Hub-Signature: sha256=... (the webhook secret)",
        _ => "",
    }
}

/// The next time a five-field schedule fires after `now`, within a year.
fn next_fire(s: &crate::cron::Schedule, now: i64) -> Option<i64> {
    let start = now / 60_000 + 1;
    (start..start + 366 * 24 * 60)
        .find(|m| s.fires_at(*m))
        .map(|m| m * 60_000)
}

/// `getFactoryIntake`: ingress URLs, secret readiness, the last delivery per source, and each
/// automation's triggers, next fire time and last run.
pub async fn get_factory_intake(state: Arc<AppState>, req: Request) -> Response {
    let ctx = factory_ctx(&req);
    let checked = match crate::server::checked(ctx.root.clone()).await {
        Ok(c) => c,
        Err(r) => return r,
    };
    let api = state.config.api.clone();
    let f = ctx.id.clone();
    let base = format!("{api}/factories/{}", f);
    let factory = checked.tree.factory_value().cloned().unwrap_or(Value::Null);
    // Webhooks.
    let webhooks: Vec<(String, Value)> = checked
        .tree
        .webhooks
        .iter()
        .map(|w| {
            (
                w.id.clone(),
                w.data.as_ref().map(|d| d.value.clone()).unwrap_or(Value::Null),
            )
        })
        .collect();
    // Providers: those factory.yaml configures and those triggers name.
    let mut providers: BTreeSet<String> = factory
        .pointer("/x-forge/providers")
        .and_then(Value::as_object)
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    let mut automations = Vec::new();
    for a in &checked.tree.automations {
        let front = a.data.as_ref().map(|m| m.front.value.clone()).unwrap_or(Value::Null);
        for t in front.get("triggers").and_then(Value::as_array).into_iter().flatten() {
            if let Some(p) = t.get("provider").and_then(Value::as_str)
                && ["github", "slack", "linear", "jira"].contains(&p)
            {
                providers.insert(p.to_string());
            }
        }
        automations.push((a.id.clone(), a.file.clone(), a.etag.clone(), front));
    }
    let every_next: BTreeMap<String, i64> = state
        .scheduler
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .every_next
        .clone()
        .into_iter()
        .collect();
    let st = state.clone();
    let res = tx(&state, move |tx, env| {
        let last_delivery = |kind: &str, source: &str| -> Result<Option<Value>, EngineError> {
            Ok(tx
                .query_row(
                    "SELECT id, status, received_at FROM webhook_deliveries
                     WHERE factory_id = ?1 AND source_kind = ?2 AND source = ?3 ORDER BY received_at DESC LIMIT 1",
                    params![f, kind, source],
                    |r| {
                        Ok(json!({
                            "id": r.get::<_, String>(0)?,
                            "status": r.get::<_, String>(1)?,
                            "receivedAt": runs::time(r.get(2)?),
                        }))
                    },
                )
                .optional()?)
        };
        let mut wh = Vec::new();
        for (name, doc) in &webhooks {
            let secret = doc.get("secretName").and_then(Value::as_str).unwrap_or("");
            let mut v = json!({
                "name": name,
                "url": format!("{base}/webhooks/{name}"),
                "authMode": doc.get("authMode").and_then(Value::as_str).unwrap_or(""),
                "secretName": secret,
                "secretSet": !secret.is_empty() && st.secret(secret).is_some(),
            });
            if let Some(s) = doc.get("signatureScheme").and_then(Value::as_str) {
                v["signatureScheme"] = json!(s);
            }
            if let Some(h) = doc.get("deliveryIdHeader").and_then(Value::as_str) {
                v["deliveryIdHeader"] = json!(h);
            }
            if let Some(d) = last_delivery("webhook", name)? {
                v["lastDelivery"] = d;
            }
            wh.push(v);
        }
        let mut pv = Vec::new();
        for p in &providers {
            let secret = factory
                .pointer(&format!("/x-forge/providers/{p}/secretName"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let mut v = json!({
                "provider": p,
                "url": format!("{base}/providers/{p}/events"),
                "scheme": provider_scheme(p),
                "secretName": secret,
                "secretSet": !secret.is_empty() && st.secret(secret).is_some(),
            });
            if let Some(d) = last_delivery("provider", p)? {
                v["lastDelivery"] = d;
            }
            pv.push(v);
        }
        let mut au = Vec::new();
        for (id, file, etag, front) in &automations {
            let enabled = front.get("enabled").and_then(Value::as_bool) != Some(false);
            let mut triggers = Vec::new();
            for t in front.get("triggers").and_then(Value::as_array).into_iter().flatten() {
                let mut tv = json!({
                    "provider": t.get("provider").and_then(Value::as_str).unwrap_or(""),
                    "event": t.get("event").and_then(Value::as_str).unwrap_or(""),
                });
                if crate::scheduler::is_schedule(t) {
                    let label = crate::scheduler::label(t).unwrap_or_default();
                    let expr = t.pointer("/schedule/cron").and_then(Value::as_str).unwrap_or("");
                    tv["schedule"] = json!(label);
                    tv["cron"] = json!(expr);
                    let next = match crate::cron::parse(expr) {
                        Ok(crate::cron::Schedule::Every(_)) => every_next.get(&format!("{f}/{id}/{label}")).copied(),
                        Ok(s) => next_fire(&s, env.now),
                        Err(_) => None,
                    };
                    if let (Some(n), true) = (next, enabled) {
                        tv["nextFireAt"] = json!(runs::time(n));
                    }
                }
                if let Some(w) = t.pointer("/filter/webhook").and_then(Value::as_str) {
                    tv["webhook"] = json!(w);
                }
                triggers.push(tv);
            }
            let last: Option<Value> = tx
                .query_row(
                    "SELECT id, status, created_at FROM runs
                     WHERE factory_id = ?1 AND json_extract(origin, '$.automation') = ?2
                     ORDER BY created_at DESC LIMIT 1",
                    params![f, id],
                    |r| {
                        Ok(json!({
                            "id": r.get::<_, String>(0)?,
                            "status": r.get::<_, String>(1)?,
                            "createdAt": runs::time(r.get(2)?),
                        }))
                    },
                )
                .optional()?;
            let mut v = json!({
                "name": id,
                "file": file,
                "etag": etag,
                "enabled": enabled,
                "triggers": triggers,
            });
            for k in ["displayName", "worker", "stage"] {
                if let Some(s) = front.get(k).and_then(Value::as_str) {
                    v[k] = json!(s);
                }
            }
            if let Some(l) = last {
                v["lastRun"] = l;
            }
            au.push(v);
        }
        Ok(json!({ "webhooks": wh, "providers": pv, "automations": au }))
    })
    .await;
    match res {
        Ok(v) => json_ok(v),
        Err(r) => r,
    }
}

// ---- runner endpoints and tokens -----------------------------------------------------------------

fn endpoint_json(tx: &rusqlite::Connection, factory: &str, name: &str, now: i64) -> Result<Option<Value>, EngineError> {
    let row: Option<(String, bool, i64)> = tx
        .query_row(
            "SELECT provider, shared, created_at FROM runner_endpoints WHERE factory_id = ?1 AND name = ?2",
            params![factory, name],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((provider, shared, created)) = row else {
        return Ok(None);
    };
    let token: Option<(String, String, i64)> = tx
        .query_row(
            "SELECT t.token_hash, t.env_name, t.created_at FROM runner_token_endpoints b
             JOIN runner_tokens t ON t.id = b.token_id
             WHERE b.factory_id = ?1 AND b.name = ?2 AND t.kind = 'endpoint' AND t.revoked_at IS NULL
             ORDER BY t.id DESC LIMIT 1",
            params![factory, name],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let mut machines = Vec::new();
    let mut st = tx.prepare(
        "SELECT id, machine, provider, names, capabilities, last_seen_at FROM runner_machines ORDER BY machine",
    )?;
    for row in st.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, i64>(5)?,
        ))
    })? {
        let (id, machine, mprov, names, caps, seen) = row?;
        if !crate::api_runs::machine_endpoints(&names)
            .iter()
            .any(|(f, n)| f == factory && n == name)
        {
            continue;
        }
        let leases: i64 = tx.query_row(
            "SELECT COUNT(*) FROM sessions WHERE machine_id = ?1 AND status IN ('preparing', 'running')",
            [&id],
            |r| r.get(0),
        )?;
        machines.push(json!({
            "id": id,
            "machine": machine,
            "provider": mprov,
            "capabilities": serde_json::from_str::<Value>(&caps).unwrap_or(json!({})),
            "lastSeenAt": runs::time(seen),
            "online": now - seen <= fleet::ONLINE_MS,
            "leases": leases,
        }));
    }
    let shared_tokens: i64 = tx.query_row(
        "SELECT COUNT(*) FROM runner_token_endpoints b JOIN runner_tokens t ON t.id = b.token_id
         WHERE b.factory_id = ?1 AND b.name = ?2 AND t.kind = 'shared' AND t.revoked_at IS NULL",
        params![factory, name],
        |r| r.get(0),
    )?;
    let mut v = json!({
        "factory": factory,
        "name": name,
        "provider": provider,
        "shared": shared,
        "createdAt": runs::time(created),
        "tokenEnv": token.as_ref().map(|t| t.1.clone()).unwrap_or_else(|| tokens::RUNNER_ENV.to_string()),
        "hasToken": token.is_some(),
        "sharedTokens": shared_tokens,
        "machines": machines,
    });
    if let Some((hash, _, at)) = token {
        v["tokenId"] = json!(&hash[..hash.len().min(12)]);
        v["tokenIssuedAt"] = json!(runs::time(at));
    }
    Ok(Some(v))
}

/// `getRunnerEndpoint`: the endpoint, its token's id and variable, and the machines serving it.
pub async fn get_runner_endpoint(state: Arc<AppState>, req: Request) -> Response {
    let factory = factory_ctx(&req).id;
    let name = segment(&req, 4);
    let res = tx(&state, move |tx, env| {
        endpoint_json(tx, &factory, &name, env.now)?
            .ok_or_else(|| EngineError::NotFound(format!("factory `{factory}` has no runner endpoint `{name}`")))
    })
    .await;
    match res {
        Ok(v) => json_ok(v),
        Err(r) => r,
    }
}

/// `deleteRunnerEndpoint`: removes the endpoint and its token bindings. Refused while a session
/// holds a lease on it.
pub async fn delete_runner_endpoint(state: Arc<AppState>, req: Request) -> Response {
    let factory = factory_ctx(&req).id;
    let name = segment(&req, 4);
    let f2 = factory.clone();
    let res = tx(&state, move |tx, env| {
        let v = endpoint_json(tx, &f2, &name, env.now)?
            .ok_or_else(|| EngineError::NotFound(format!("factory `{f2}` has no runner endpoint `{name}`")))?;
        let leased: i64 = tx.query_row(
            "SELECT COUNT(*) FROM sessions WHERE factory_id = ?1 AND COALESCE(runner, 'host') = ?2
               AND status IN ('preparing', 'running')",
            params![f2, name],
            |r| r.get(0),
        )?;
        if leased > 0 {
            return Err(EngineError::Conflict(format!(
                "{leased} session(s) hold a lease on endpoint `{name}`; wait for them or cancel their runs"
            )));
        }
        // Its own token stops working; shared tokens lose it, and one left with nothing stops.
        tx.execute(
            "UPDATE runner_tokens SET revoked_at = ?3 WHERE revoked_at IS NULL AND kind = 'endpoint'
               AND id IN (SELECT token_id FROM runner_token_endpoints WHERE factory_id = ?1 AND name = ?2)",
            params![f2, name, env.now],
        )?;
        tx.execute(
            "DELETE FROM runner_token_endpoints WHERE factory_id = ?1 AND name = ?2",
            params![f2, name],
        )?;
        tx.execute(
            "UPDATE runner_tokens SET revoked_at = ?1 WHERE kind = 'shared' AND revoked_at IS NULL
               AND NOT EXISTS (SELECT 1 FROM runner_token_endpoints b WHERE b.token_id = runner_tokens.id)",
            [env.now],
        )?;
        tx.execute(
            "DELETE FROM runner_endpoints WHERE factory_id = ?1 AND name = ?2",
            params![f2, name],
        )?;
        Ok(v)
    })
    .await;
    state.forget_status(&factory);
    match res {
        Ok(v) => json_ok(v),
        Err(r) => r,
    }
}

// ---- scores -------------------------------------------------------------------------------------

/// `listScores`: scores across the factory's runs, newest first.
pub async fn list_scores(state: Arc<AppState>, req: Request) -> Response {
    let factory = factory_ctx(&req).id;
    let scorer = query(&req, "scorer").filter(|s| !s.is_empty());
    let since = query(&req, "since").and_then(|v| parse_since(&v)).unwrap_or(0);
    let limit = parse_limit(&req, 500, 2000);
    let res = tx(&state, move |tx, _| {
        let mut st = tx.prepare(
            "SELECT sc.run_id, v.seq, v.stage, sc.scorer, sc.label, sc.score, sc.passing_score, sc.passed,
                    sc.created_at, sm.superseded_at
             FROM scores sc LEFT JOIN stage_visits v ON v.id = sc.visit_id
             JOIN scorer_samples sm ON sm.id = sc.sample_id
             WHERE sc.factory_id = ?1 AND (?2 IS NULL OR sc.scorer = ?2) AND sc.created_at >= ?3
             ORDER BY sc.created_at DESC, sc.rowid DESC LIMIT ?4",
        )?;
        let scores = st
            .query_map(params![factory, scorer, since, limit], |r| {
                let mut m = Map::new();
                m.insert("run".into(), json!(r.get::<_, String>(0)?));
                runs::put(&mut m, "visit", r.get::<_, Option<i64>>(1)?);
                runs::put(&mut m, "stage", r.get::<_, Option<String>>(2)?);
                m.insert("scorer".into(), json!(r.get::<_, String>(3)?));
                m.insert("label".into(), json!(r.get::<_, String>(4)?));
                m.insert("score".into(), json!(r.get::<_, f64>(5)?));
                m.insert("passingScore".into(), json!(r.get::<_, f64>(6)?));
                m.insert("passed".into(), json!(r.get::<_, bool>(7)?));
                m.insert("createdAt".into(), json!(runs::time(r.get(8)?)));
                runs::put(&mut m, "supersededAt", runs::opt_time(r.get(9)?));
                Ok(Value::Object(m))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        // Per scorer: label counts and pass rate of the current decisions.
        let mut by: BTreeMap<String, (i64, i64, BTreeMap<String, i64>)> = BTreeMap::new();
        for s in scores.iter().filter(|s| s.get("supersededAt").is_none()) {
            let e = by.entry(s["scorer"].as_str().unwrap_or("").to_string()).or_default();
            e.0 += 1;
            if s["passed"].as_bool() == Some(true) {
                e.1 += 1;
            }
            *e.2.entry(s["label"].as_str().unwrap_or("").to_string()).or_default() += 1;
        }
        let summary: Vec<Value> = by
            .into_iter()
            .map(|(name, (n, p, labels))| {
                json!({ "scorer": name, "judged": n, "passed": p, "passRate": p as f64 / n.max(1) as f64, "labels": labels })
            })
            .collect();
        Ok(json!({ "scores": scores, "scorers": summary }))
    })
    .await;
    match res {
        Ok(v) => json_ok(v),
        Err(r) => r,
    }
}

// ---- forge links --------------------------------------------------------------------------------

fn link_json(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    Ok(json!({
        "id": r.get::<_, String>(0)?,
        "label": r.get::<_, String>(1)?,
        "url": r.get::<_, String>(2)?,
        "createdAt": runs::time(r.get(3)?),
        "updatedAt": runs::time(r.get(4)?),
    }))
}

/// Every linked forge's origin, for the console's `connect-src`.
pub fn link_origins(state: &AppState) -> Vec<String> {
    let mut db = state.db();
    let mut out = Vec::new();
    if let Ok(mut st) = db.conn().prepare("SELECT url FROM forge_links ORDER BY id")
        && let Ok(rows) = st.query_map([], |r| r.get::<_, String>(0))
    {
        for u in rows.flatten() {
            if let Ok(o) = Origin::parse(&u) {
                out.push(o.serialize());
            }
        }
    }
    out
}

/// `listForgeLinks`: the linked forges.
pub async fn list_forge_links(state: Arc<AppState>, _req: Request) -> Response {
    let res = tx(&state, |tx, _| {
        let mut st = tx.prepare("SELECT id, label, url, created_at, updated_at FROM forge_links ORDER BY id")?;
        let links = st.query_map([], link_json)?.collect::<Result<Vec<_>, _>>()?;
        Ok(json!({ "links": links }))
    })
    .await;
    match res {
        Ok(v) => json_ok(v),
        Err(r) => r,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PutLink {
    label: String,
    url: String,
}

/// `putForgeLink`: adds or replaces a link. The URL must be `https` unless it is loopback.
pub async fn put_forge_link(state: Arc<AppState>, req: Request) -> Response {
    let id = segment(&req, 2);
    if !crate::factories::id_ok(&id) {
        return problem(
            StatusCode::BAD_REQUEST,
            format!("`{id}` is not a link id; use 1 to 40 lower-case letters, digits and `-`"),
            json!({}),
        );
    }
    let b: PutLink = match body(req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    let label = b.label.trim().to_string();
    if label.is_empty() || label.len() > 80 {
        return problem(StatusCode::BAD_REQUEST, "label must be 1 to 80 characters", json!({}));
    }
    let origin = match Origin::parse(b.url.trim()) {
        Ok(o) => o,
        Err(e) => {
            return problem(
                StatusCode::BAD_REQUEST,
                format!("url must be the forge's base URL, scheme://host[:port]: {e}"),
                json!({}),
            );
        }
    };
    if origin.scheme != "https" && !crate::server::host_is_loopback(&origin.host) {
        return problem(
            StatusCode::BAD_REQUEST,
            "url must be https unless it is loopback, so a token for it never crosses the network in clear text",
            json!({}),
        );
    }
    let url = origin.serialize();
    if url.eq_ignore_ascii_case(
        &Origin::parse(&state.config.api)
            .map(|o| o.serialize())
            .unwrap_or_default(),
    ) {
        return problem(StatusCode::BAD_REQUEST, "that is this forge's own URL", json!({}));
    }
    let res = tx(&state, move |tx, env| {
        let existed: bool = tx
            .query_row("SELECT 1 FROM forge_links WHERE id = ?1", [&id], |_| Ok(true))
            .optional()?
            .unwrap_or(false);
        tx.execute(
            "INSERT INTO forge_links (id, label, url, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)
             ON CONFLICT (id) DO UPDATE SET label = excluded.label, url = excluded.url, updated_at = excluded.updated_at",
            params![id, label, url, env.now],
        )?;
        let v = tx.query_row(
            "SELECT id, label, url, created_at, updated_at FROM forge_links WHERE id = ?1",
            [&id],
            link_json,
        )?;
        Ok((existed, v))
    })
    .await;
    match res {
        Ok((existed, v)) => {
            let status = if existed { StatusCode::OK } else { StatusCode::CREATED };
            (status, axum::Json(v)).into_response()
        }
        Err(r) => r,
    }
}

/// `deleteForgeLink`.
pub async fn delete_forge_link(state: Arc<AppState>, req: Request) -> Response {
    let id = segment(&req, 2);
    let res = tx(&state, move |tx, _| {
        let v = tx
            .query_row(
                "SELECT id, label, url, created_at, updated_at FROM forge_links WHERE id = ?1",
                [&id],
                link_json,
            )
            .optional()?
            .ok_or_else(|| EngineError::NotFound(format!("no forge link `{id}`")))?;
        tx.execute("DELETE FROM forge_links WHERE id = ?1", [&id])?;
        Ok(v)
    })
    .await;
    match res {
        Ok(v) => json_ok(v),
        Err(r) => r,
    }
}

/// The console page's policy with each linked forge's origin added to `connect-src`, so the
/// console can call them.
pub fn console_csp(csp: &str, origins: &[String]) -> String {
    if origins.is_empty() {
        return csp.to_string();
    }
    let extra = origins.join(" ");
    csp.split(';')
        .map(|d| {
            let t = d.trim();
            if t.starts_with("connect-src") {
                format!(" {t} {extra}")
            } else {
                d.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(";")
        .trim()
        .to_string()
}

/// Adds the `status` of each factory to a `listFactories` body.
pub async fn add_health(state: &Arc<AppState>, rows: &[FactoryRow], list: &mut [Value]) -> Result<(), Response> {
    for (row, v) in rows.iter().zip(list.iter_mut()) {
        let (s, _) = status_of(state, row).await?;
        v["status"] = json!({ "health": s["health"], "reasons": s["reasons"] });
    }
    Ok(())
}

// ---- resolved settings (getFactory?resolved=true) ------------------------------------------------

/// A field's value and the file and place it came from.
fn from(value: Value, file: &str, at: &str) -> Value {
    json!({ "value": value, "from": if at.is_empty() { file.to_string() } else { format!("{file} {at}") } })
}

/// Each inherited field of a worker, automation or scorer, with where its value comes from:
/// the file itself, `workerDefaults` or `scorerDefaults`, or the factory root.
fn resolved_fields(
    own: &Value,
    own_file: &str,
    defaults: Option<&Value>,
    defaults_at: &str,
    root: &Value,
    keys: &[&str],
) -> Value {
    let mut out = Map::new();
    for k in keys {
        if let Some(v) = own.get(*k) {
            out.insert(k.to_string(), from(v.clone(), own_file, ""));
        } else if let Some(v) = defaults.and_then(|d| d.get(*k)) {
            out.insert(k.to_string(), from(v.clone(), "factory.yaml", defaults_at));
        } else if *k == "networkPolicy"
            && let Some(v) = root.get("networkPolicy")
        {
            out.insert(k.to_string(), from(v.clone(), "factory.yaml", "networkPolicy"));
        }
    }
    Value::Object(out)
}

const WORKER_KEYS: [&str; 8] = [
    "model",
    "harness",
    "runner",
    "secrets",
    "mcpServers",
    "networkPolicy",
    "requiredRepos",
    "skills",
];

/// Adds `resolved` to each worker, automation and scorer of a `getFactory` body.
pub fn add_resolved(view: &mut Value, c: &validate::Checked) {
    let root = c.tree.factory_value().cloned().unwrap_or(Value::Null);
    let wd = root.get("workerDefaults").cloned();
    let sd = root.get("scorerDefaults").cloned();
    let fronts: BTreeMap<String, (String, Value)> = c
        .tree
        .workers
        .iter()
        .filter_map(|w| Some((w.id.clone(), (w.file.clone(), w.data.as_ref()?.front.value.clone()))))
        .collect();
    if let Some(items) = view.get_mut("workers").and_then(Value::as_array_mut) {
        for v in items {
            let Some(id) = v
                .get("id")
                .or_else(|| v.get("name"))
                .and_then(Value::as_str)
                .map(str::to_string)
            else {
                continue;
            };
            if let Some((file, front)) = fronts.get(&id) {
                v["resolved"] = resolved_fields(front, file, wd.as_ref(), "workerDefaults", &root, &WORKER_KEYS);
            }
        }
    }
    let autos: BTreeMap<String, (String, Value)> = c
        .tree
        .automations
        .iter()
        .filter_map(|a| Some((a.id.clone(), (a.file.clone(), a.data.as_ref()?.front.value.clone()))))
        .collect();
    if let Some(items) = view.get_mut("automations").and_then(Value::as_array_mut) {
        for v in items {
            let Some(id) = v
                .get("id")
                .or_else(|| v.get("name"))
                .and_then(Value::as_str)
                .map(str::to_string)
            else {
                continue;
            };
            let Some((file, front)) = autos.get(&id) else { continue };
            // The automation's overrides, over its target worker, over workerDefaults.
            let target = front
                .get("worker")
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| c.blueprint.as_ref().map(|b| b.worker.clone()));
            let mut r = match target.as_ref().and_then(|t| fronts.get(t)) {
                Some((wf, wfront)) => resolved_fields(wfront, wf, wd.as_ref(), "workerDefaults", &root, &WORKER_KEYS),
                None => json!({}),
            };
            for k in WORKER_KEYS {
                if let Some(val) = front.get(k) {
                    r[k] = from(val.clone(), file, "");
                }
            }
            v["resolved"] = r;
        }
    }
    let scorers: BTreeMap<String, (String, Value)> = c
        .tree
        .scorers
        .iter()
        .filter_map(|s| Some((s.id.clone(), (s.file.clone(), s.data.as_ref()?.front.value.clone()))))
        .collect();
    if let Some(items) = view.get_mut("scorers").and_then(Value::as_array_mut) {
        for v in items {
            let Some(id) = v
                .get("id")
                .or_else(|| v.get("slug"))
                .or_else(|| v.get("name"))
                .and_then(Value::as_str)
                .map(str::to_string)
            else {
                continue;
            };
            if let Some((file, front)) = scorers.get(&id) {
                v["resolved"] = resolved_fields(
                    front,
                    file,
                    sd.as_ref(),
                    "scorerDefaults",
                    &root,
                    &["model", "runner", "mcpServers"],
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csp_adds_linked_origins_to_connect_src() {
        let csp = "default-src 'none'; connect-src 'self'; img-src 'self'";
        assert_eq!(console_csp(csp, &[]), csp);
        assert_eq!(
            console_csp(csp, &["https://eu.example".into()]),
            "default-src 'none'; connect-src 'self' https://eu.example; img-src 'self'"
        );
    }
}
