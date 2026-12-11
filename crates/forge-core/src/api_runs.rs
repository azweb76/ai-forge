//! Handlers for runs, gates, runners and sessions (phase 2), and runner endpoints (phase 3).

use crate::runs::{self, EngineError, Env};
use crate::server::{AppState, Caller, problem};
use crate::{packet, tokens, validate};
use axum::extract::Request;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::sync::Arc;

const MAX_BODY: usize = 1 << 20;

fn engine_error(e: EngineError) -> Response {
    match e {
        EngineError::NotFound(m) => problem(StatusCode::NOT_FOUND, m, json!({})),
        EngineError::Conflict(m) => problem(StatusCode::CONFLICT, m, json!({})),
        EngineError::Forbidden(m) => problem(StatusCode::FORBIDDEN, m, json!({})),
        EngineError::BadRequest(m) => problem(StatusCode::BAD_REQUEST, m, json!({})),
        EngineError::Unprocessable(m, d) => problem(StatusCode::UNPROCESSABLE_ENTITY, m, json!({ "diagnostics": d })),
        EngineError::Db(e) => {
            tracing::error!("database: {e}");
            problem(StatusCode::INTERNAL_SERVER_ERROR, "the database failed", json!({}))
        }
    }
}

fn forbidden(m: impl Into<String>) -> Response {
    problem(StatusCode::FORBIDDEN, m, json!({}))
}

pub(crate) fn json_ok(v: Value) -> Response {
    axum::Json(v).into_response()
}

/// Reads and parses a JSON body. Unknown or missing fields are a 400.
///
/// The body must say it is JSON in `Content-Type` (415 otherwise). A cross-site HTML form can
/// send only `application/x-www-form-urlencoded`, `multipart/form-data` or `text/plain`, so this
/// refuses a forged form post even from a browser that sends no `Origin`.
pub(crate) async fn body<T: DeserializeOwned>(req: Request) -> Result<T, Response> {
    let json = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .map(|v| v.trim().to_ascii_lowercase())
        .is_some_and(|v| v == "application/json" || (v.starts_with("application/") && v.ends_with("+json")));
    if !json {
        return Err(problem(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "the body must be JSON, sent with Content-Type: application/json",
            json!({}),
        ));
    }
    let bytes = axum::body::to_bytes(req.into_body(), MAX_BODY).await.map_err(|_| {
        problem(
            StatusCode::BAD_REQUEST,
            "the body is too large or unreadable",
            json!({}),
        )
    })?;
    serde_json::from_slice(&bytes).map_err(|e| {
        problem(
            StatusCode::BAD_REQUEST,
            format!("the body does not match the schema: {e}"),
            json!({}),
        )
    })
}

/// The `n`th path segment, percent-decoded.
pub(crate) fn segment(req: &Request, n: usize) -> String {
    let raw = req.uri().path().split('/').nth(n).unwrap_or("");
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(b) = u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("zz"), 16)
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(crate) fn query(req: &Request, key: &str) -> Option<String> {
    req.uri().query()?.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        (k == key).then(|| v.to_string())
    })
}

pub(crate) fn caller(req: &Request) -> Caller {
    req.extensions()
        .get::<Caller>()
        .cloned()
        .expect("dispatch sets the caller")
}

/// Runs `f` on a blocking thread with the database, inside one transaction that commits on `Ok`.
async fn tx<T: Send + 'static>(
    state: &Arc<AppState>,
    f: impl FnOnce(&rusqlite::Transaction, &Env) -> Result<T, EngineError> + Send + 'static,
) -> Result<T, Response> {
    let state = state.clone();
    tokio::task::spawn_blocking(move || {
        let env = state.env();
        let mut db = state.db();
        let tx = db.conn().transaction()?;
        runs::tick(&tx, &env)?;
        let out = f(&tx, &env);
        match out {
            Ok(v) => {
                tx.commit()?;
                Ok(v)
            }
            Err(e) => {
                drop(tx);
                Err(e)
            }
        }
    })
    .await
    .map_err(|e| {
        tracing::error!("database task failed: {e}");
        problem(
            StatusCode::INTERNAL_SERVER_ERROR,
            "the request failed unexpectedly",
            json!({}),
        )
    })?
    .map_err(engine_error)
}

// ---- runs ----------------------------------------------------------------------------------

pub async fn list_runs(state: Arc<AppState>, _req: Request) -> Response {
    let root = state.factory_root();
    match tx(&state, move |tx, _| runs::list_runs(tx, &root, 100)).await {
        Ok(v) => json_ok(v),
        Err(r) => r,
    }
}

pub async fn create_run(state: Arc<AppState>, req: Request) -> Response {
    let request: runs::CreateRun = match body(req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    if request.intent.len() > 65536 {
        return problem(
            StatusCode::BAD_REQUEST,
            "intent is longer than 65536 characters",
            json!({}),
        );
    }
    let root = state.config.factory.clone();
    let checked = match tokio::task::spawn_blocking(move || validate::check(&root)).await {
        Ok(c) => c,
        Err(_) => {
            return problem(
                StatusCode::INTERNAL_SERVER_ERROR,
                "validation failed unexpectedly",
                json!({}),
            );
        }
    };
    let result = tx(&state, move |tx, env| {
        let id = runs::create_run(tx, env, &checked, &request)?;
        let view = runs::run_view(tx, &id, env.now)?;
        Ok((id, view))
    })
    .await;
    match result {
        Ok((id, view)) => {
            let mut r = (StatusCode::CREATED, axum::Json(view)).into_response();
            if let Ok(v) = HeaderValue::from_str(&format!("/runs/{id}")) {
                r.headers_mut().insert(header::LOCATION, v);
            }
            r
        }
        Err(r) => r,
    }
}

pub async fn get_run(state: Arc<AppState>, req: Request) -> Response {
    let id = segment(&req, 2);
    match tx(&state, move |tx, env| runs::run_view(tx, &id, env.now)).await {
        Ok(v) => json_ok(v),
        Err(r) => r,
    }
}

pub async fn cancel_run(state: Arc<AppState>, req: Request) -> Response {
    let id = segment(&req, 2);
    match tx(&state, move |tx, env| {
        runs::cancel_run(tx, env, &id)?;
        runs::run_view(tx, &id, env.now)
    })
    .await
    {
        Ok(v) => json_ok(v),
        Err(r) => r,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    answer: String,
}

pub async fn answer_gate(state: Arc<AppState>, req: Request) -> Response {
    let id = segment(&req, 2);
    let gate = segment(&req, 4);
    let who = match caller(&req) {
        Caller::Operator { hash } => format!("operator:{}", &hash[..8]),
        Caller::Runner { .. } => return forbidden("runner tokens cannot answer gates"),
    };
    let Answer { answer } = match body(req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    if answer.len() > 65536 {
        return problem(
            StatusCode::BAD_REQUEST,
            "answer is longer than 65536 characters",
            json!({}),
        );
    }
    match tx(&state, move |tx, env| {
        runs::answer_gate(tx, env, &id, &gate, &answer, &who)?;
        runs::run_view(tx, &id, env.now)
    })
    .await
    {
        Ok(v) => json_ok(v),
        Err(r) => r,
    }
}

// ---- runners -------------------------------------------------------------------------------

/// Runner providers this server places sessions on: `host` runs the agent on the runner's
/// machine, `docker` in a container there.
pub const PROVIDERS: [&str; 2] = ["host", "docker"];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Register {
    machine: String,
    names: Vec<String>,
    provider: String,
    #[serde(default)]
    capabilities: Option<serde_json::Map<String, Value>>,
}

pub async fn register_runner(state: Arc<AppState>, req: Request) -> Response {
    let Caller::Runner { hash, endpoints } = caller(&req) else {
        return forbidden("registerRunner takes a runner token");
    };
    let r: Register = match body(req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    if r.machine.trim().is_empty()
        || r.machine.len() > 255
        || r.names.is_empty()
        || r.names.iter().any(|n| n.is_empty())
    {
        return problem(
            StatusCode::BAD_REQUEST,
            "machine and names must not be empty",
            json!({}),
        );
    }
    if !PROVIDERS.contains(&r.provider.as_str()) {
        return problem(
            StatusCode::BAD_REQUEST,
            format!(
                "provider `{}` is not supported; this server runs {}",
                r.provider,
                PROVIDERS.join(" and ")
            ),
            json!({}),
        );
    }
    for n in &r.names {
        match endpoints.iter().find(|(name, _)| name == n) {
            None => return forbidden(format!("the token is not bound to runner `{n}`")),
            Some((_, p)) if *p != r.provider => {
                return problem(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    format!("runner `{n}` is a `{p}` endpoint, not `{}`", r.provider),
                    json!({ "diagnostics": [] }),
                );
            }
            _ => {}
        }
    }
    let lease_seconds = state.lease_ms() / 1000;
    let res = tx(&state, move |tx, env| {
        let mut names = r.names.clone();
        names.sort();
        names.dedup();
        let caps = Value::Object(r.capabilities.clone().unwrap_or_default()).to_string();
        let existing: Option<String> = tx
            .query_row(
                "SELECT id FROM runner_machines WHERE machine = ?1 AND provider = ?2",
                params![r.machine, r.provider],
                |row| row.get(0),
            )
            .optional()?;
        let id = match existing {
            Some(id) => {
                tx.execute(
                    "UPDATE runner_machines SET names = ?2, capabilities = ?3, token_hash = ?4, last_seen_at = ?5 WHERE id = ?1",
                    params![id, json!(names).to_string(), caps, hash, env.now],
                )?;
                id
            }
            None => {
                let id = runs::new_id("mach");
                tx.execute(
                    "INSERT INTO runner_machines (id, machine, provider, names, capabilities, token_hash, registered_at, last_seen_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
                    params![id, r.machine, r.provider, json!(names).to_string(), caps, hash, env.now],
                )?;
                id
            }
        };
        Ok(json!({
            "machineId": id,
            "machine": r.machine,
            "names": names,
            "provider": r.provider,
            "leaseSeconds": lease_seconds,
        }))
    })
    .await;
    match res {
        Ok(v) => json_ok(v),
        Err(r) => r,
    }
}

pub async fn list_runners(state: Arc<AppState>, _req: Request) -> Response {
    let res = tx(&state, |tx, _| {
        let mut machines = Vec::new();
        {
            let mut st = tx.prepare(
                "SELECT id, machine, provider, names, capabilities, registered_at, last_seen_at, last_session
                 FROM runner_machines ORDER BY machine, provider",
            )?;
            let rows = st.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, i64>(6)?,
                    r.get::<_, Option<String>>(7)?,
                ))
            })?;
            for row in rows {
                let (id, machine, provider, names, caps, reg, seen, last) = row?;
                let mut lst = tx.prepare(
                    "SELECT id, lease_expires_at FROM sessions WHERE machine_id = ?1 AND status IN ('preparing', 'running')
                     ORDER BY claimed_at",
                )?;
                let leases: Vec<Value> = lst
                    .query_map([&id], |r| {
                        Ok(json!({ "sessionId": r.get::<_, String>(0)?, "leaseExpiresAt": runs::time(r.get(1)?) }))
                    })?
                    .collect::<Result<_, _>>()?;
                let mut m = json!({
                    "id": id,
                    "machine": machine,
                    "provider": provider,
                    "names": serde_json::from_str::<Value>(&names).unwrap_or(json!([])),
                    "capabilities": serde_json::from_str::<Value>(&caps).unwrap_or(json!({})),
                    "registeredAt": runs::time(reg),
                    "lastSeenAt": runs::time(seen),
                    "leases": leases,
                });
                if let Some(l) = last {
                    m["lastSession"] = Value::String(l);
                }
                machines.push(m);
            }
        }
        let mut st = tx.prepare(
            "SELECT name, provider, env_name, created_at FROM runner_endpoints WHERE revoked_at IS NULL ORDER BY name",
        )?;
        let endpoints: Vec<Value> = st
            .query_map([], |r| {
                Ok(json!({
                    "name": r.get::<_, String>(0)?,
                    "provider": r.get::<_, String>(1)?,
                    "tokenEnv": r.get::<_, String>(2)?,
                    "createdAt": runs::time(r.get(3)?),
                }))
            })?
            .collect::<Result<_, _>>()?;
        Ok(json!({ "machines": machines, "endpoints": endpoints }))
    })
    .await;
    match res {
        Ok(v) => json_ok(v),
        Err(r) => r,
    }
}

// ---- sessions ------------------------------------------------------------------------------

/// The runner names a runner token serves, or a 403 for anything else.
fn runner_names(req: &Request) -> Result<(String, Vec<String>), Response> {
    match caller(req) {
        Caller::Runner { hash, endpoints } => Ok((hash, endpoints.into_iter().map(|(n, _)| n).collect())),
        Caller::Operator { .. } => Err(forbidden("this operation takes a runner token")),
    }
}

/// A session may be touched only by a token bound to its runner (`host` for none).
fn check_session_runner(tx: &rusqlite::Transaction, session: &str, names: &[String]) -> Result<(), EngineError> {
    let runner: Option<Option<String>> = tx
        .query_row("SELECT runner FROM sessions WHERE id = ?1", [session], |r| r.get(0))
        .optional()?;
    let Some(runner) = runner else {
        return Err(EngineError::NotFound(format!("no session {session}")));
    };
    let name = runner.unwrap_or_else(|| runs::HOST_RUNNER.to_string());
    if names.contains(&name) {
        Ok(())
    } else {
        Err(EngineError::Forbidden(format!(
            "the token is not bound to runner `{name}`"
        )))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ClaimReq {
    machine_id: String,
}

pub async fn claim_session(state: Arc<AppState>, req: Request) -> Response {
    let (hash, names) = match runner_names(&req) {
        Ok(x) => x,
        Err(r) => return r,
    };
    let ClaimReq { machine_id } = match body(req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    let res = tx(&state, move |tx, env| {
        let row: Option<(String, String, String)> = tx
            .query_row(
                "SELECT names, token_hash, provider FROM runner_machines WHERE id = ?1",
                [&machine_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((machine_names, machine_hash, provider)) = row else {
            return Err(EngineError::NotFound(format!(
                "no machine {machine_id}; register first"
            )));
        };
        let machine_names: Vec<String> = serde_json::from_str(&machine_names).unwrap_or_default();
        if !tokens::hashes_equal(&machine_hash, &hash) || machine_names.iter().any(|n| !names.contains(n)) {
            return Ok(Err(()));
        }
        Ok(Ok(runs::claim(tx, env, &machine_names, &machine_id, &provider)?))
    })
    .await;
    let claim = match res {
        Ok(Ok(c)) => c,
        Ok(Err(())) => {
            return forbidden("the token did not register this machine, or is no longer bound to its runners");
        }
        Err(r) => return r,
    };
    let c = match claim {
        runs::ClaimOutcome::Empty => return json_ok(json!({ "claimed": false })),
        runs::ClaimOutcome::Refused {
            session_id,
            runner,
            detail,
        } => {
            return problem(
                StatusCode::UNPROCESSABLE_ENTITY,
                detail,
                json!({
                    "type": "urn:forge:problem:provider-refused",
                    "sessionId": session_id,
                    "runner": runner,
                    "diagnostics": [],
                }),
            );
        }
        runs::ClaimOutcome::Claimed(c) => *c,
    };
    let prompt = packet::render_prompt(&c.packet, &packet::nonce());
    let mut session = json!({
        "sessionId": c.session_id,
        "leaseId": c.lease_id,
        "leaseExpiresAt": runs::time(c.lease_expires_at),
        "kind": c.kind,
        "runId": c.run_id,
        "stage": c.stage,
        "attempt": c.attempt,
        "prompt": prompt,
        "argv": c.packet["argv"].clone(),
        "repositories": c.packet["repositories"].clone(),
        "secrets": c.secrets,
        "mcpServers": c.mcp_servers,
        "missingSecrets": c.missing_secrets,
        "runner": runner_view(&c.runner, c.runner_spec.as_ref()),
    });
    session["packet"] = c.packet;
    json_ok(json!({ "claimed": true, "session": session }))
}

/// The runner a session was placed on: its name and, when it has one, its runner file.
fn runner_view(name: &str, spec: Option<&Value>) -> Value {
    let mut v = json!({ "name": name });
    if let Some(s) = spec {
        v["spec"] = s.clone();
    }
    v
}

/// Runs a session operation after checking the token's runner names.
async fn session_op<T: Send + 'static>(
    state: &Arc<AppState>,
    session: String,
    names: Vec<String>,
    f: impl FnOnce(&rusqlite::Transaction, &Env, &str) -> Result<T, EngineError> + Send + 'static,
) -> Result<T, Response> {
    tx(state, move |tx, env| {
        check_session_runner(tx, &session, &names)?;
        f(tx, env, &session)
    })
    .await
}

pub async fn heartbeat_session(state: Arc<AppState>, req: Request) -> Response {
    let id = segment(&req, 2);
    let (_, names) = match runner_names(&req) {
        Ok(x) => x,
        Err(r) => return r,
    };
    let hb: runs::Heartbeat = match body(req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    if hb
        .placement
        .as_ref()
        .is_some_and(|p| Value::Object(p.clone()).to_string().len() > 4096)
    {
        return problem(
            StatusCode::BAD_REQUEST,
            "placement is larger than 4096 bytes",
            json!({}),
        );
    }
    let lease = hb.lease_id.clone();
    let res = session_op(&state, id, names, move |tx, env, s| runs::heartbeat(tx, env, s, &hb)).await;
    match res {
        Ok((exp, status)) => json_ok(json!({
            "leaseId": lease,
            "leaseExpiresAt": runs::time(exp),
            "status": status,
        })),
        Err(r) => r,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct LogReq {
    lease_id: String,
    seq: i64,
    chunk: String,
}

pub async fn append_session_log(state: Arc<AppState>, req: Request) -> Response {
    let id = segment(&req, 2);
    let (_, names) = match runner_names(&req) {
        Ok(x) => x,
        Err(r) => return r,
    };
    let l: LogReq = match body(req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    if l.seq < 0 || l.chunk.len() > 65536 {
        return problem(
            StatusCode::BAD_REQUEST,
            "seq must be 0 or more and chunk at most 65536 bytes",
            json!({}),
        );
    }
    let res = session_op(&state, id, names, move |tx, env, s| {
        runs::append_log(tx, env, s, &l.lease_id, l.seq, &l.chunk)
    })
    .await;
    match res {
        Ok((seq, duplicate)) => json_ok(json!({ "seq": seq, "duplicate": duplicate })),
        Err(r) => r,
    }
}

pub async fn get_session_log(state: Arc<AppState>, req: Request) -> Response {
    let id = segment(&req, 2);
    let after = match query(&req, "after").map(|a| a.parse::<i64>()) {
        None => 0,
        Some(Ok(n)) if n >= 0 => n,
        _ => {
            return problem(
                StatusCode::BAD_REQUEST,
                "after must be a non-negative integer",
                json!({}),
            );
        }
    };
    match tx(&state, move |tx, _| runs::session_log(tx, &id, after)).await {
        Ok(v) => json_ok(v),
        Err(r) => r,
    }
}

pub async fn submit_session_result(state: Arc<AppState>, req: Request) -> Response {
    let id = segment(&req, 2);
    let (_, names) = match runner_names(&req) {
        Ok(x) => x,
        Err(r) => return r,
    };
    let s: runs::SubmitResult = match body(req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    if s.error.as_ref().is_some_and(|e| e.len() > 4096) {
        return problem(
            StatusCode::BAD_REQUEST,
            "error is longer than 4096 characters",
            json!({}),
        );
    }
    let res = session_op(&state, id, names, move |tx, env, sid| {
        runs::submit_result(tx, env, sid, &s)
    })
    .await;
    match res {
        Ok(a) => json_ok(serde_json::to_value(a).unwrap()),
        Err(r) => r,
    }
}

// ---- runner endpoints (phase 3) ------------------------------------------------------------

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct PutEndpoint {
    provider: String,
    #[serde(default)]
    token_env: Option<String>,
}

/// A runner name is a file name under `runners/`: letters, digits, `.`, `_` and `-`.
pub fn runner_name_ok(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 128
        && !n.starts_with('.')
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn env_name_ok(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 128
        && !n.starts_with(|c: char| c.is_ascii_digit())
        && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `putRunnerEndpoint`: creates or replaces the endpoint for one runner name and issues a new
/// token bound to it. The old token stops working at once. The token is in the response only.
pub async fn put_runner_endpoint(state: Arc<AppState>, req: Request) -> Response {
    let Caller::Operator { .. } = caller(&req) else {
        return forbidden("putRunnerEndpoint takes the operator token");
    };
    let name = segment(&req, 2);
    let b: PutEndpoint = match body(req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    if !runner_name_ok(&name) {
        return problem(
            StatusCode::BAD_REQUEST,
            format!("`{name}` is not a runner name; use letters, digits, `.`, `_` and `-`"),
            json!({}),
        );
    }
    if !PROVIDERS.contains(&b.provider.as_str()) {
        return problem(
            StatusCode::BAD_REQUEST,
            format!(
                "provider `{}` is not supported; use {}",
                b.provider,
                PROVIDERS.join(" or ")
            ),
            json!({}),
        );
    }
    if name == runs::HOST_RUNNER && b.provider != "host" {
        return problem(
            StatusCode::UNPROCESSABLE_ENTITY,
            "the `host` endpoint serves stages with no runner and stays a `host` provider",
            json!({ "diagnostics": [] }),
        );
    }
    let env_name = b.token_env.unwrap_or_else(|| tokens::RUNNER_ENV.to_string());
    if !env_name_ok(&env_name) {
        return problem(
            StatusCode::BAD_REQUEST,
            format!("`{env_name}` is not an environment variable name"),
            json!({}),
        );
    }
    // A name with no runner file is allowed, so a runner can be set up before the file lands,
    // but the response says so.
    let file = state.config_factory().join("runners").join(format!("{name}.yaml"));
    let has_file = name == runs::HOST_RUNNER || file.is_file();
    let token = tokens::new_runner_token();
    let hash = tokens::hash(&token);
    let provider = b.provider.clone();
    let env_for_db = env_name.clone();
    let n = name.clone();
    let res = tx(&state, move |tx, env| {
        tx.execute(
            "INSERT INTO runner_endpoints (name, provider, token_hash, env_name, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (name) DO UPDATE SET provider = excluded.provider, token_hash = excluded.token_hash,
                 env_name = excluded.env_name, created_at = excluded.created_at, revoked_at = NULL",
            params![n, provider, hash, env_for_db, env.now],
        )?;
        Ok(env.now)
    })
    .await;
    match res {
        Ok(at) => {
            let mut v = json!({
                "name": name,
                "provider": b.provider,
                "tokenEnv": env_name,
                "token": token,
                "createdAt": runs::time(at),
                "runnerFile": has_file,
            });
            if !has_file {
                v["warning"] = Value::String(format!(
                    "runners/{name}.yaml does not exist in FORGE_FACTORY; no stage resolves to this runner yet"
                ));
            }
            let mut resp = json_ok(v);
            resp.headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            resp
        }
        Err(r) => r,
    }
}
