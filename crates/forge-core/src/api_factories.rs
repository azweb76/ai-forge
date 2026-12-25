//! Handlers for factories and tokens (phase 4b): `listFactories`, `putFactory`, `deleteFactory`,
//! `createRunnerToken`, and the admin and operator token operations.

use crate::api_runs::{body, caller, env_name_ok, json_ok, runner_name_ok, segment, tx};
use crate::db::{FACTORY_COLS, FactoryRow, factory_row};
use crate::runs::{self, EngineError};
use crate::server::{AppState, problem};
use crate::{factories, tokens};
use axum::extract::Request;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;

pub fn factory_json(f: &FactoryRow) -> Value {
    let mut v = json!({
        "id": f.id,
        "displayName": f.display_name,
        "sourceKind": "dir",
        "source": f.source,
        "enabled": f.enabled,
        "createdAt": runs::time(f.created_at),
        "updatedAt": runs::time(f.updated_at),
    });
    if let Some(at) = f.removed_at {
        v["removedAt"] = json!(runs::time(at));
    }
    if let Some(g) = f.git.as_deref().and_then(|g| serde_json::from_str::<Value>(g).ok()) {
        v["git"] = g;
    }
    v
}

fn no_store(mut r: Response) -> Response {
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

/// `listFactories`: every factory the token reaches.
pub async fn list_factories(state: Arc<AppState>, req: Request) -> Response {
    let c = caller(&req);
    let req = req;
    let res = tx(&state, move |tx, _| {
        let mut st = tx.prepare(&format!(
            "SELECT {FACTORY_COLS} FROM factories WHERE removed_at IS NULL ORDER BY id"
        ))?;
        let rows: Vec<FactoryRow> = st.query_map([], factory_row)?.collect::<Result<_, _>>()?;
        Ok(rows)
    })
    .await;
    let with_status = crate::api_runs::query(&req, "status").is_some_and(|v| v == "true" || v == "1");
    match res {
        Ok(rows) => {
            let rows: Vec<FactoryRow> = rows.into_iter().filter(|f| c.sees(&f.id)).collect();
            let mut list: Vec<Value> = rows.iter().map(factory_json).collect();
            if with_status && let Err(r) = crate::api_fleet::add_health(&state, &rows, &mut list).await {
                return r;
            }
            json_ok(json!({ "factories": list, "admin": c.is_admin() }))
        }
        Err(r) => r,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PutFactory {
    source: Option<String>,
    #[serde(default)]
    enabled: Option<bool>,
    /// Phase 10: the factory's own repository, for publishing console edits.
    #[serde(default)]
    git: Option<crate::changes::FactoryGit>,
}

/// `putFactory`: adds a factory or changes its registered directory.
pub async fn put_factory(state: Arc<AppState>, req: Request) -> Response {
    let id = segment(&req, 2);
    if !factories::id_ok(&id) {
        return problem(
            StatusCode::BAD_REQUEST,
            format!("`{id}` is not a factory id; use 1 to 40 lower-case letters, digits and `-`"),
            json!({}),
        );
    }
    let b: PutFactory = match body(req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    if state.predefined_factory_defaults && (b.enabled == Some(false) || b.git.is_some()) {
        return problem(
            StatusCode::GONE,
            "factory-wide pausing and publishing console edits have been retired",
            json!({}),
        );
    }
    let managed_root = factories::managed_root(&state.config.db);
    let managed = b.source.is_none();
    let dir = if let Some(source) = &b.source {
        if source.trim().is_empty() || source.len() > 4096 || source.contains('\0') {
            return problem(StatusCode::BAD_REQUEST, "source must be a directory path", json!({}));
        }
        let dir = factories::absolute(Path::new(source.trim()));
        if !dir.is_dir() {
            return problem(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("{} is not a directory on the server's host", dir.display()),
                json!({ "diagnostics": [] }),
            );
        }
        dir
    } else {
        if b.git.is_some() {
            return problem(
                StatusCode::BAD_REQUEST,
                "import a directory to configure a repository",
                json!({}),
            );
        }
        managed_root.join(&id)
    };
    let name = factories::display_name(&dir).unwrap_or_else(|| id.clone());
    let source = dir.to_string_lossy().into_owned();
    // Phase 10: a `git` block names the factory's repository; turning publishing on needs a clean
    // checkout of the base branch whose origin is that repository.
    let git = match &b.git {
        None => None,
        Some(g) => match crate::changes::check_git(&state, &dir, g).await {
            Ok(g) => Some(serde_json::to_string(&g).expect("git serialises")),
            Err(r) => return r,
        },
    };
    let res = tx(&state, move |tx, env| {
        let all: Vec<FactoryRow> = {
            let mut st = tx.prepare(&format!("SELECT {FACTORY_COLS} FROM factories ORDER BY id"))?;
            st.query_map([], factory_row)?.collect::<Result<_, _>>()?
        };
        let existing = all.iter().find(|f| f.id == id).cloned();
        if existing.as_ref().is_some_and(|f| f.removed_at.is_some()) {
            return Err(EngineError::Conflict(format!(
                "the factory `{id}` was removed; its id is kept for its runs' history, so pick another id"
            )));
        }
        if managed && existing.is_some() {
            return Err(EngineError::Conflict(format!("factory `{id}` already exists")));
        }
        for f in all.iter().filter(|f| f.id != id && f.removed_at.is_none()) {
            if factories::overlaps(&dir, Path::new(&f.source)) {
                let how = if dir == Path::new(&f.source) {
                    "is the directory of"
                } else {
                    "overlaps the directory of"
                };
                return Err(EngineError::Conflict(format!(
                    "{} {how} factory `{}` ({}); two factories may not share a directory or sit inside one another",
                    dir.display(),
                    f.id,
                    f.source
                )));
            }
        }
        let enabled = b.enabled.unwrap_or(existing.as_ref().is_none_or(|f| f.enabled));
        // A request without `git` keeps the block the factory has.
        let git = git.or_else(|| existing.as_ref().and_then(|f| f.git.clone()));
        if managed {
            factories::create_factory_directory(&managed_root, &dir)?;
        }
        tx.execute(
            "INSERT INTO factories (id, display_name, source, enabled, created_at, updated_at, git)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6)
             ON CONFLICT (id) DO UPDATE SET display_name = excluded.display_name, source = excluded.source,
                 enabled = excluded.enabled, updated_at = excluded.updated_at, git = excluded.git",
            params![id, name, source, enabled, env.now, git],
        )?;
        let row = tx.query_row(
            &format!("SELECT {FACTORY_COLS} FROM factories WHERE id = ?1"),
            [&id],
            factory_row,
        )?;
        Ok((existing.is_none(), row))
    })
    .await;
    match res {
        Ok((created, row)) => {
            tracing::info!("putFactory {} {}", row.id, row.source);
            let status = if created { StatusCode::CREATED } else { StatusCode::OK };
            (status, axum::Json(factory_json(&row))).into_response()
        }
        Err(r) => r,
    }
}

/// `deleteFactory`: marks the factory removed once no run is in progress. Its endpoints' tokens
/// stop working; its rows stay for history.
pub async fn delete_factory(state: Arc<AppState>, req: Request) -> Response {
    let id = segment(&req, 2);
    let res = tx(&state, move |tx, env| {
        let row = tx
            .query_row(
                &format!("SELECT {FACTORY_COLS} FROM factories WHERE id = ?1 AND removed_at IS NULL"),
                [&id],
                factory_row,
            )
            .optional()?
            .ok_or_else(|| EngineError::NotFound(format!("no factory `{id}`")))?;
        let open: i64 = tx.query_row(
            "SELECT COUNT(*) FROM runs WHERE factory_id = ?1 AND status IN ('running', 'gated')",
            [&id],
            |r| r.get(0),
        )?;
        if open > 0 {
            return Err(EngineError::Conflict(format!(
                "factory `{id}` has {open} run(s) that are not finished; cancel them or let them finish first"
            )));
        }
        tx.execute(
            "UPDATE factories SET removed_at = ?2, updated_at = ?2, enabled = 0 WHERE id = ?1",
            params![id, env.now],
        )?;
        // Tokens whose every endpoint is in this factory stop working; shared tokens lose it.
        tx.execute(
            "UPDATE runner_tokens SET revoked_at = ?2
             WHERE revoked_at IS NULL AND id IN (SELECT token_id FROM runner_token_endpoints WHERE factory_id = ?1)
               AND NOT EXISTS (SELECT 1 FROM runner_token_endpoints b
                               WHERE b.token_id = runner_tokens.id AND b.factory_id <> ?1)",
            params![id, env.now],
        )?;
        tx.execute(
            "DELETE FROM runner_token_endpoints WHERE factory_id = ?1
               AND token_id IN (SELECT id FROM runner_tokens WHERE revoked_at IS NULL)",
            [&id],
        )?;
        let mut row = row;
        row.removed_at = Some(env.now);
        row.enabled = false;
        row.updated_at = env.now;
        Ok(row)
    })
    .await;
    match res {
        Ok(row) => {
            tracing::info!("deleteFactory {}", row.id);
            json_ok(factory_json(&row))
        }
        Err(r) => r,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct RunnerTokenReq {
    endpoints: Vec<String>,
    #[serde(default)]
    token_env: Option<String>,
}

/// `createRunnerToken`: one token for shared endpoints in several factories.
pub async fn create_runner_token(state: Arc<AppState>, req: Request) -> Response {
    let b: RunnerTokenReq = match body(req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    let mut pairs: Vec<(String, String)> = Vec::new();
    for e in &b.endpoints {
        let Some((f, n)) = e.split_once('/') else {
            return problem(
                StatusCode::BAD_REQUEST,
                format!("`{e}` is not an endpoint; write it as factory/name"),
                json!({}),
            );
        };
        if !factories::id_ok(f) || !runner_name_ok(n) {
            return problem(
                StatusCode::BAD_REQUEST,
                format!("`{e}` is not an endpoint; write it as factory/name"),
                json!({}),
            );
        }
        let p = (f.to_string(), n.to_string());
        if !pairs.contains(&p) {
            pairs.push(p);
        }
    }
    if pairs.is_empty() || pairs.len() > 256 {
        return problem(StatusCode::BAD_REQUEST, "name 1 to 256 endpoints", json!({}));
    }
    let env_name = b.token_env.unwrap_or_else(|| tokens::RUNNER_ENV.to_string());
    if !env_name_ok(&env_name) {
        return problem(
            StatusCode::BAD_REQUEST,
            format!("`{env_name}` is not an environment variable name"),
            json!({}),
        );
    }
    let token = tokens::new_runner_token();
    let hash = tokens::hash(&token);
    let token_id = hash[..hash.len().min(12)].to_string();
    let env_db = env_name.clone();
    let res = tx(&state, move |tx, env| {
        let mut provider: Option<String> = None;
        for (f, n) in &pairs {
            let row: Option<(String, bool)> = tx
                .query_row(
                    "SELECT e.provider, e.shared FROM runner_endpoints e JOIN factories f ON f.id = e.factory_id
                     WHERE e.factory_id = ?1 AND e.name = ?2 AND f.removed_at IS NULL",
                    params![f, n],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let Some((p, shared)) = row else {
                return Err(EngineError::Unprocessable(
                    format!("there is no endpoint {f}/{n}; create it with putRunnerEndpoint first"),
                    vec![],
                ));
            };
            if !shared {
                return Err(EngineError::Unprocessable(
                    format!("endpoint {f}/{n} is not shared; its factory's operator must set shared: true first"),
                    vec![],
                ));
            }
            match &provider {
                Some(q) if *q != p => {
                    return Err(EngineError::Unprocessable(
                        format!("endpoint {f}/{n} is a `{p}` endpoint, but the others are `{q}`; a token serves one provider"),
                        vec![],
                    ));
                }
                _ => provider = Some(p),
            }
        }
        tx.execute(
            "INSERT INTO runner_tokens (token_hash, env_name, kind, created_at) VALUES (?1, ?2, 'shared', ?3)",
            params![hash, env_db, env.now],
        )?;
        let id = tx.last_insert_rowid();
        for (f, n) in &pairs {
            tx.execute(
                "INSERT INTO runner_token_endpoints (token_id, factory_id, name) VALUES (?1, ?2, ?3)",
                params![id, f, n],
            )?;
        }
        Ok((pairs, provider.unwrap_or_default(), env.now))
    })
    .await;
    match res {
        Ok((pairs, provider, at)) => no_store(
            (
                StatusCode::CREATED,
                axum::Json(json!({
                    "id": token_id,
                    "endpoints": pairs.iter().map(|(f, n)| json!({ "factory": f, "name": n })).collect::<Vec<_>>(),
                    "provider": provider,
                    "tokenEnv": env_name,
                    "token": token,
                    "createdAt": runs::time(at),
                })),
            )
                .into_response(),
        ),
        Err(r) => r,
    }
}

/// The active runner tokens, shared ones first: `(id, kind, hash, tokenEnv, createdAt,
/// revokedAt, endpoints)`. Per-endpoint tokens are listed only with `endpoint_tokens`.
fn runner_tokens(
    tx: &rusqlite::Transaction,
    with_revoked: bool,
    endpoint_tokens: bool,
) -> Result<Vec<Value>, EngineError> {
    let mut st = tx.prepare(
        "SELECT id, token_hash, env_name, created_at, revoked_at, kind FROM runner_tokens
         WHERE (kind = 'shared' OR ?2) AND (?1 OR revoked_at IS NULL) ORDER BY kind DESC, created_at, id",
    )?;
    let rows: Vec<(i64, String, String, i64, Option<i64>, String)> = st
        .query_map(params![with_revoked, endpoint_tokens], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
        })?
        .collect::<Result<_, _>>()?;
    let mut out = Vec::new();
    for (id, hash, env_name, created, revoked, kind) in rows {
        let mut st = tx.prepare(
            "SELECT b.factory_id, b.name, e.provider FROM runner_token_endpoints b
             LEFT JOIN runner_endpoints e ON e.factory_id = b.factory_id AND e.name = b.name
             WHERE b.token_id = ?1 ORDER BY b.factory_id, b.name",
        )?;
        let eps: Vec<(String, String, Option<String>)> = st
            .query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<_, _>>()?;
        let provider = eps.iter().find_map(|e| e.2.clone()).unwrap_or_default();
        let mut v = json!({
            "id": &hash[..hash.len().min(12)],
            "hash": hash,
            "kind": kind,
            "provider": provider,
            "tokenEnv": env_name,
            "endpoints": eps.iter().map(|(f, n, _)| json!({ "factory": f, "name": n })).collect::<Vec<_>>(),
            "createdAt": runs::time(created),
        });
        if let Some(r) = revoked {
            v["revokedAt"] = json!(runs::time(r));
        }
        out.push(v);
    }
    Ok(out)
}

fn without_hash(mut v: Value) -> Value {
    if let Some(m) = v.as_object_mut() {
        m.remove("hash");
    }
    v
}

/// `listRunnerTokens`: the active shared runner tokens, and with `?kind=all` each endpoint's own
/// token too, never the tokens themselves.
pub async fn list_runner_tokens(state: Arc<AppState>, req: Request) -> Response {
    let all = crate::api_runs::query(&req, "kind").is_some_and(|k| k == "all");
    match tx(&state, move |tx, _| runner_tokens(tx, false, all)).await {
        Ok(list) => json_ok(json!({ "tokens": list.into_iter().map(without_hash).collect::<Vec<_>>() })),
        Err(r) => r,
    }
}

/// `revokeRunnerToken`: revokes a shared or per-endpoint runner token by the start of its id.
pub async fn revoke_runner_token(state: Arc<AppState>, req: Request) -> Response {
    let id = segment(&req, 2);
    let res = tx(&state, move |tx, env| {
        let list = runner_tokens(tx, false, true)?;
        let hits: Vec<&Value> = list
            .iter()
            .filter(|t| id.len() >= 8 && t["hash"].as_str().is_some_and(|h| h.starts_with(&id)))
            .collect();
        let t = match hits.as_slice() {
            [t] => (*t).clone(),
            [] => return Err(EngineError::NotFound(format!("no active runner token `{id}`"))),
            _ => {
                return Err(EngineError::Conflict(format!(
                    "`{id}` matches more than one token; give more of its id"
                )));
            }
        };
        tx.execute(
            "UPDATE runner_tokens SET revoked_at = ?2 WHERE token_hash = ?1",
            params![t["hash"].as_str().unwrap_or(""), env.now],
        )?;
        let mut t = t;
        t["revokedAt"] = json!(runs::time(env.now));
        Ok(without_hash(t))
    })
    .await;
    match res {
        Ok(t) => {
            tracing::info!("revokeRunnerToken {}", t["id"].as_str().unwrap_or(""));
            json_ok(t)
        }
        Err(r) => r,
    }
}

// ---- admin and operator tokens ------------------------------------------------------------------

fn token_json(t: &crate::db::OperatorToken) -> Value {
    let mut v = json!({
        "id": t.id(),
        "admin": t.factories.is_none(),
        "factories": t.factories.clone().unwrap_or_default(),
        "createdAt": t.created_at,
    });
    if let Some(r) = &t.revoked_at {
        v["revokedAt"] = json!(r);
    }
    v
}

pub async fn list_operator_tokens(state: Arc<AppState>, _req: Request) -> Response {
    let st = state.clone();
    match tokio::task::spawn_blocking(move || st.db().active_operator_tokens()).await {
        Ok(Ok(list)) => json_ok(json!({ "tokens": list.iter().map(token_json).collect::<Vec<_>>() })),
        _ => problem(StatusCode::INTERNAL_SERVER_ERROR, "the database failed", json!({})),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OperatorTokenReq {
    #[serde(default)]
    admin: bool,
    #[serde(default)]
    factories: Vec<String>,
}

pub async fn create_operator_token(state: Arc<AppState>, req: Request) -> Response {
    let b: OperatorTokenReq = match body(req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    let mut list = b.factories.clone();
    list.sort();
    list.dedup();
    if b.admin && !list.is_empty() {
        return problem(
            StatusCode::BAD_REQUEST,
            "an admin token reaches every factory; send admin or factories, not both",
            json!({}),
        );
    }
    if !b.admin && list.is_empty() {
        return problem(
            StatusCode::BAD_REQUEST,
            "name the factories the operator token reaches, or ask for an admin token",
            json!({}),
        );
    }
    if list.len() > 256 || list.iter().any(|f| !factories::id_ok(f)) {
        return problem(StatusCode::BAD_REQUEST, "factories must be factory ids", json!({}));
    }
    let token = tokens::new_operator_token();
    let hash = tokens::hash(&token);
    let st = state.clone();
    let scope = (!b.admin).then_some(list);
    let res = tokio::task::spawn_blocking(
        move || -> Result<Result<crate::db::OperatorToken, String>, anyhow::Error> {
            let db = st.db();
            if let Some(fs) = &scope {
                for f in fs {
                    if db.factory(f)?.is_none_or(|r| r.removed_at.is_some()) {
                        return Ok(Err(format!("there is no factory `{f}`")));
                    }
                }
            }
            db.add_scoped_token(&hash, tokens::OPERATOR_ENV, scope.as_deref())?;
            st.reload_operator_tokens(&db)?;
            let t = db
                .operator_tokens(false)?
                .into_iter()
                .find(|t| t.hash == hash)
                .ok_or_else(|| anyhow::anyhow!("the new token is missing"))?;
            Ok(Ok(t))
        },
    )
    .await;
    match res {
        Ok(Ok(Ok(t))) => {
            let mut v = token_json(&t);
            v["token"] = json!(token);
            v["tokenEnv"] = json!(tokens::OPERATOR_ENV);
            tracing::info!("createOperatorToken {}", t.id());
            no_store((StatusCode::CREATED, axum::Json(v)).into_response())
        }
        Ok(Ok(Err(m))) => problem(StatusCode::UNPROCESSABLE_ENTITY, m, json!({ "diagnostics": [] })),
        _ => problem(StatusCode::INTERNAL_SERVER_ERROR, "the database failed", json!({})),
    }
}

pub async fn revoke_operator_token(state: Arc<AppState>, req: Request) -> Response {
    let id = segment(&req, 2);
    let st = state.clone();
    let res = tokio::task::spawn_blocking(
        move || -> anyhow::Result<Result<crate::db::OperatorToken, (StatusCode, String)>> {
            let db = st.db();
            let list = db.active_operator_tokens()?;
            let hits: Vec<_> = list
                .iter()
                .filter(|t| id.len() >= 8 && t.hash.starts_with(&id))
                .collect();
            let t = match hits.as_slice() {
                [t] => (*t).clone(),
                [] => return Ok(Err((StatusCode::NOT_FOUND, format!("no active token `{id}`")))),
                _ => {
                    return Ok(Err((
                        StatusCode::CONFLICT,
                        format!("`{id}` matches more than one token; give more of its id"),
                    )));
                }
            };
            if t.factories.is_none() && list.iter().filter(|x| x.factories.is_none()).count() == 1 {
                return Ok(Err((
                    StatusCode::CONFLICT,
                    "this is the last admin token; make another first, or use forge serve --rotate-admin-token".into(),
                )));
            }
            db.revoke_operator_token(&t.hash)?;
            st.reload_operator_tokens(&db)?;
            let mut t = t;
            t.revoked_at = db
                .operator_tokens(true)?
                .into_iter()
                .find(|x| x.hash == t.hash)
                .and_then(|x| x.revoked_at);
            Ok(Ok(t))
        },
    )
    .await;
    match res {
        Ok(Ok(Ok(t))) => {
            tracing::info!("revokeOperatorToken {}", t.id());
            json_ok(token_json(&t))
        }
        Ok(Ok(Err((status, m)))) => problem(status, m, json!({})),
        _ => problem(StatusCode::INTERNAL_SERVER_ERROR, "the database failed", json!({})),
    }
}
