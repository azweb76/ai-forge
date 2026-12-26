//! Handlers for runs, gates, runners and sessions (phase 2), and runner endpoints (phase 3).

use crate::runs::{self, EngineError, Env};
use crate::server::{AppState, Caller, factory_ctx, problem};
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

pub(crate) fn engine_error(e: EngineError) -> Response {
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
    let bytes = body_bytes(req).await?;
    serde_json::from_slice(&bytes).map_err(|e| {
        problem(
            StatusCode::BAD_REQUEST,
            format!("the body does not match the schema: {e}"),
            json!({}),
        )
    })
}

/// The raw body of a request that says it is JSON (415 otherwise), up to 1 MiB.
pub(crate) async fn body_bytes(req: Request) -> Result<axum::body::Bytes, Response> {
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
    axum::body::to_bytes(req.into_body(), MAX_BODY).await.map_err(|_| {
        problem(
            StatusCode::BAD_REQUEST,
            "the body is too large or unreadable",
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
pub(crate) async fn tx<T: Send + 'static>(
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

/// 404 unless `run` belongs to `factory`, so a run id under another factory's path is not found.
fn run_in_factory(tx: &rusqlite::Transaction, run: &str, factory: &str) -> Result<(), EngineError> {
    let f: Option<Option<String>> = tx
        .query_row("SELECT factory_id FROM runs WHERE id = ?1", [run], |r| r.get(0))
        .optional()?;
    match f {
        Some(Some(f)) if f == factory => Ok(()),
        _ => Err(EngineError::NotFound(format!("no run {run} in factory `{factory}`"))),
    }
}

/// `listRuns`: newest first, filtered by `status` and `since`, paged with `cursor` and `limit`.
pub async fn list_runs(state: Arc<AppState>, req: Request) -> Response {
    let factory = factory_ctx(&req).id;
    let q = match crate::api_fleet::RunQuery::from_request(&req, vec![factory]) {
        Ok(q) => q,
        Err(r) => return r,
    };
    match tx(&state, move |tx, _| crate::api_fleet::runs_page(tx, &q)).await {
        Ok(v) => json_ok(v),
        Err(r) => r,
    }
}

pub async fn create_run(state: Arc<AppState>, req: Request) -> Response {
    let ctx = factory_ctx(&req);
    if !ctx.enabled {
        return problem(
            StatusCode::CONFLICT,
            format!(
                "factory `{}` is disabled; enable it with putFactory to start runs",
                ctx.id
            ),
            json!({}),
        );
    }
    let service = matches!(caller(&req), Caller::Service);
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
    let root = ctx.root.clone();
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
    let origin = match crate::api_intake::create_run_origin(&checked, &request, service) {
        Ok(o) => o,
        Err(r) => return r,
    };
    let result = tx(&state, move |tx, env| {
        let id = runs::create_run(tx, env, &ctx.id, &checked, &request, origin)?;
        let view = runs::run_view(tx, &id, env.now)?;
        Ok((id, view))
    })
    .await;
    match result {
        Ok((id, view)) => {
            let f = view["factory"].as_str().unwrap_or_default().to_string();
            let mut r = (StatusCode::CREATED, axum::Json(view)).into_response();
            if let Ok(v) = HeaderValue::from_str(&format!("/factories/{f}/runs/{id}")) {
                r.headers_mut().insert(header::LOCATION, v);
            }
            r
        }
        Err(r) => r,
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum RerunMode {
    All,
    Failed,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RerunRequest {
    mode: RerunMode,
}

pub async fn rerun(state: Arc<AppState>, req: Request) -> Response {
    let ctx = factory_ctx(&req);
    if !ctx.enabled {
        return problem(StatusCode::CONFLICT, "enable the factory before rerunning", json!({}));
    }
    let id = segment(&req, 4);
    let request: RerunRequest = match body(req).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let root = ctx.root.clone();
    let Ok(checked) = tokio::task::spawn_blocking(move || validate::check(&root)).await else {
        return problem(
            StatusCode::INTERNAL_SERVER_ERROR,
            "validation failed unexpectedly",
            json!({}),
        );
    };
    match tx(&state, move |tx, env| {
        run_in_factory(tx, &id, &ctx.id)?;
        let new_run = runs::rerun(
            tx,
            env,
            &ctx.id,
            &checked,
            &id,
            matches!(request.mode, RerunMode::Failed),
        )?;
        runs::run_view(tx, &new_run, env.now)
    })
    .await
    {
        Ok(view) => (StatusCode::CREATED, axum::Json(view)).into_response(),
        Err(response) => response,
    }
}

pub async fn get_run(state: Arc<AppState>, req: Request) -> Response {
    let id = segment(&req, 4);
    let factory = factory_ctx(&req).id;
    match tx(&state, move |tx, env| {
        run_in_factory(tx, &id, &factory)?;
        runs::run_view(tx, &id, env.now)
    })
    .await
    {
        Ok(v) => json_ok(v),
        Err(r) => r,
    }
}

pub async fn cancel_run(state: Arc<AppState>, req: Request) -> Response {
    let id = segment(&req, 4);
    let factory = factory_ctx(&req).id;
    match tx(&state, move |tx, env| {
        run_in_factory(tx, &id, &factory)?;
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
    let id = segment(&req, 4);
    let gate = segment(&req, 6);
    let factory = factory_ctx(&req).id;
    let who = match caller(&req) {
        Caller::Operator { hash, .. } => operator_label(hash.as_deref()),
        Caller::Runner { .. } | Caller::Service => return forbidden("only an operator answers gates"),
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
    let run = id.clone();
    match tx(&state, move |tx, env| {
        run_in_factory(tx, &id, &factory)?;
        runs::answer_gate(tx, env, &id, &gate, &answer, &who)?;
        Ok(())
    })
    .await
    {
        Ok(()) => {
            // An answer can finish the run, which its task scorers grade.
            score_client(&state, &run).await;
            match tx(&state, move |tx, env| runs::run_view(tx, &run, env.now)).await {
                Ok(v) => json_ok(v),
                Err(r) => r,
            }
        }
        Err(r) => r,
    }
}

// ---- scores (phase 6) ----------------------------------------------------------------------

pub async fn score_run(state: Arc<AppState>, req: Request) -> Response {
    score(state, req, false).await
}

/// `rescoreRun`: marks the current decisions for a visit or the task superseded, then scores it
/// again with every applicable scorer sampled, so each judge runs again with the scorer in the
/// run's snapshot. The earlier decisions stay for history.
pub async fn rescore_run(state: Arc<AppState>, req: Request) -> Response {
    score(state, req, true).await
}

async fn score(state: Arc<AppState>, req: Request, again: bool) -> Response {
    let ctx = factory_ctx(&req);
    let id = segment(&req, 4);
    let by = match caller(&req) {
        Caller::Operator { hash, .. } => operator_label(hash.as_deref()),
        Caller::Service if !again => "service".to_string(),
        Caller::Service => return forbidden("rescoreRun takes an operator token"),
        Caller::Runner { .. } => return forbidden("a runner does not score runs"),
    };
    state.forget_status(&ctx.id);
    let request: crate::score::ScoreRequest = match body(req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    // The live tree is only for runs whose snapshot predates kept scorers.
    let kept = {
        let (id, factory) = (id.clone(), ctx.id.clone());
        match tx(&state, move |tx, _| {
            run_in_factory(tx, &id, &factory)?;
            runs::scorers_kept(tx, &id)
        })
        .await
        {
            Ok(k) => k,
            Err(r) => return r,
        }
    };
    let checked = if kept {
        None
    } else {
        Some(crate::server::checked(ctx.root.clone()).await.ok())
    };
    let factory = ctx.id.clone();
    let res = tx(&state, move |tx, env| {
        run_in_factory(tx, &id, &factory)?;
        let snap = runs::snapshot_of(tx, &id)?;
        let scorers = match &checked {
            None => crate::score::scorers_in(&snap),
            Some(_) if !snap.scorers.is_empty() => crate::score::scorers_in(&snap),
            Some(Some(c)) => crate::score::scorers(c),
            Some(None) => Err(EngineError::Unprocessable(
                "the factory's files could not be read to find its scorers".into(),
                vec![],
            )),
        };
        // An older run whose scorers cannot be read shows why on the run, until they can.
        let scorers = match scorers {
            Ok(s) => s,
            Err(EngineError::Unprocessable(why, diags)) => {
                tx.execute(
                    "UPDATE runs SET scoring_blocked = ?2 WHERE id = ?1",
                    rusqlite::params![id, why],
                )?;
                return Ok(Err((why, diags)));
            }
            Err(e) => return Err(e),
        };
        tx.execute("UPDATE runs SET scoring_blocked = NULL WHERE id = ?1", [&id])?;
        let scorers = if again {
            crate::score::supersede(tx, env, &id, request.visit)?;
            scorers
                .into_iter()
                .map(|mut s| {
                    s.sampling_rate = 100.0;
                    s
                })
                .collect()
        } else {
            scorers
        };
        crate::score::score_run(tx, env, &id, &scorers, &request, &by).map(Ok)
    })
    .await;
    match res {
        Ok(Ok((true, v))) => (StatusCode::CREATED, axum::Json(v)).into_response(),
        Ok(Ok((false, v))) => json_ok(v),
        Ok(Err((why, diags))) => problem(StatusCode::UNPROCESSABLE_ENTITY, why, json!({ "diagnostics": diags })),
        Err(r) => r,
    }
}

/// Asks `scoreRun` for runs whose scoring was left unfinished, such as by a restart. The
/// scheduler loop calls it every tick.
pub async fn score_sweep(state: &Arc<AppState>) {
    let Ok(runs) = tx(state, |tx, _| crate::score::pending_runs(tx, 20)).await else {
        return;
    };
    for run in runs {
        score_client(state, &run).await;
    }
}

/// The scorer client: asks `scoreRun`, as the service, to score each stored visit of `run` that
/// is not scored yet, and the run once it is `done`. It goes through the router like any other
/// caller, so `scoreRun` checks the service credential and the factory. A failure is logged and
/// asked again after the run's next stored result.
pub(crate) async fn score_client(state: &Arc<AppState>, run: &str) {
    let r = run.to_string();
    let pending = tx(state, move |tx, _| crate::score::pending(tx, &r)).await;
    let Ok((factory, visits, task)) = pending else {
        return;
    };
    let mut bodies: Vec<Value> = visits.into_iter().map(|v| json!({ "visit": v })).collect();
    if task {
        bodies.push(json!({}));
    }
    let origin = state.config.origin();
    for b in bodies {
        let req = axum::http::Request::builder()
            .method("POST")
            .uri(format!("/factories/{factory}/runs/{run}/scores"))
            .header(header::HOST, format!("{}:{}", origin.host, origin.port))
            .header(header::AUTHORIZATION, format!("Bearer {}", state.service_token()))
            .header(header::CONTENT_TYPE, "application/json")
            .body(axum::body::Body::from(b.to_string()))
            .expect("request builds");
        let resp = match tower::ServiceExt::oneshot(crate::server::app(state.clone()), req).await {
            Ok(r) => r,
            Err(e) => match e {},
        };
        let status = resp.status();
        if !status.is_success() {
            let bytes = axum::body::to_bytes(resp.into_body(), 1 << 16)
                .await
                .unwrap_or_default();
            tracing::warn!(
                "scoring run {run} ({b}) returned {status}: {}",
                String::from_utf8_lossy(&bytes)
            );
        }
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
    // `name` means every endpoint of that name the token is bound to; `factory/name` one. The
    // runners `forge serve` starts beside itself serve every endpoint of their provider.
    let mut pairs: Vec<(String, String)> = Vec::new();
    let local = state.is_local_runner(&hash);
    if local {
        pairs = endpoints
            .iter()
            .filter(|(_, _, p)| *p == r.provider)
            .map(|(f, n, _)| (f.clone(), n.clone()))
            .collect();
    }
    for n in r.names.iter().filter(|_| !local) {
        let hits: Vec<&(String, String, String)> = match n.split_once('/') {
            Some((f, name)) => endpoints.iter().filter(|(ef, en, _)| ef == f && en == name).collect(),
            None => endpoints.iter().filter(|(_, en, _)| en == n).collect(),
        };
        if hits.is_empty() {
            return forbidden(format!("the token is not bound to runner `{n}`"));
        }
        for (f, name, p) in hits {
            if *p != r.provider {
                return problem(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    format!("runner `{f}/{name}` is a `{p}` endpoint, not `{}`", r.provider),
                    json!({ "diagnostics": [] }),
                );
            }
            let pair = (f.clone(), name.clone());
            if !pairs.contains(&pair) {
                pairs.push(pair);
            }
        }
    }
    pairs.sort();
    let lease_seconds = state.lease_ms() / 1000;
    let res = tx(&state, move |tx, env| {
        let stored: Vec<Value> = pairs.iter().map(|(f, n)| json!({ "factory": f, "name": n })).collect();
        let names: Vec<String> = pairs.iter().map(|(f, n)| format!("{f}/{n}")).collect();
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
                    params![id, json!(stored).to_string(), caps, hash, env.now],
                )?;
                id
            }
            None => {
                let id = runs::new_id("mach");
                tx.execute(
                    "INSERT INTO runner_machines (id, machine, provider, names, capabilities, token_hash, registered_at, last_seen_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
                    params![id, r.machine, r.provider, json!(stored).to_string(), caps, hash, env.now],
                )?;
                id
            }
        };
        Ok(json!({
            "machineId": id,
            "machine": r.machine,
            "names": names,
            "endpoints": stored,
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

/// A machine's stored endpoints, `[{factory, name}]`.
pub(crate) fn machine_endpoints(names: &str) -> Vec<(String, String)> {
    serde_json::from_str::<Vec<Value>>(names)
        .unwrap_or_default()
        .iter()
        .filter_map(|v| {
            Some((
                v.get("factory")?.as_str()?.to_string(),
                v.get("name")?.as_str()?.to_string(),
            ))
        })
        .collect()
}

pub async fn list_runners(state: Arc<AppState>, req: Request) -> Response {
    let c = caller(&req);
    let only = query(&req, "factory").filter(|f| !f.is_empty());
    if let Some(f) = &only
        && !c.sees(f)
    {
        return problem(StatusCode::NOT_FOUND, format!("no factory `{f}`"), json!({}));
    }
    let wanted = move |f: &str| c.sees(f) && only.as_deref().is_none_or(|o| o == f);
    let res = tx(&state, move |tx, _| {
        let live: Vec<String> = {
            let mut st = tx.prepare("SELECT id FROM factories WHERE removed_at IS NULL")?;
            st.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?
        };
        let shown = |f: &str| wanted(f) && live.iter().any(|l| l == f);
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
                // A machine shows the endpoints the caller may see, and only if it serves one.
                let eps: Vec<(String, String)> = machine_endpoints(&names)
                    .into_iter()
                    .filter(|(f, _)| shown(f))
                    .collect();
                if eps.is_empty() {
                    continue;
                }
                let mut lst = tx.prepare(
                    "SELECT id, lease_expires_at, factory_id FROM sessions
                     WHERE machine_id = ?1 AND status IN ('preparing', 'running') ORDER BY claimed_at",
                )?;
                let leases: Vec<Value> = lst
                    .query_map([&id], |r| {
                        Ok((
                            json!({ "sessionId": r.get::<_, String>(0)?, "leaseExpiresAt": runs::time(r.get(1)?) }),
                            r.get::<_, Option<String>>(2)?,
                        ))
                    })?
                    .filter_map(|x| x.ok())
                    .filter(|(_, f)| f.as_deref().is_some_and(&shown))
                    .map(|(v, _)| v)
                    .collect();
                let last_visible: Option<String> = match last {
                    Some(l) => tx
                        .query_row("SELECT factory_id FROM sessions WHERE id = ?1", [&l], |r| {
                            r.get::<_, Option<String>>(0)
                        })
                        .optional()?
                        .flatten()
                        .filter(|f| shown(f))
                        .map(|_| l),
                    None => None,
                };
                let mut m = json!({
                    "id": id,
                    "machine": machine,
                    "provider": provider,
                    "names": eps.iter().map(|(f, n)| format!("{f}/{n}")).collect::<Vec<_>>(),
                    "endpoints": eps.iter().map(|(f, n)| json!({ "factory": f, "name": n })).collect::<Vec<_>>(),
                    "capabilities": serde_json::from_str::<Value>(&caps).unwrap_or(json!({})),
                    "registeredAt": runs::time(reg),
                    "lastSeenAt": runs::time(seen),
                    "leases": leases,
                });
                if let Some(l) = last_visible {
                    m["lastSession"] = Value::String(l);
                }
                machines.push(m);
            }
        }
        let mut st = tx.prepare(
            "SELECT e.factory_id, e.name, e.provider, e.shared, e.created_at,
                    (SELECT t.env_name FROM runner_token_endpoints b JOIN runner_tokens t ON t.id = b.token_id
                     WHERE b.factory_id = e.factory_id AND b.name = e.name AND t.kind = 'endpoint'
                       AND t.revoked_at IS NULL ORDER BY t.id DESC LIMIT 1)
             FROM runner_endpoints e ORDER BY e.factory_id, e.name",
        )?;
        let endpoints: Vec<Value> = st
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    json!({
                        "factory": r.get::<_, String>(0)?,
                        "name": r.get::<_, String>(1)?,
                        "provider": r.get::<_, String>(2)?,
                        "shared": r.get::<_, bool>(3)?,
                        "createdAt": runs::time(r.get(4)?),
                        "tokenEnv": r.get::<_, Option<String>>(5)?.unwrap_or_else(|| tokens::RUNNER_ENV.to_string()),
                    }),
                ))
            })?
            .filter_map(|x| x.ok())
            .filter(|(f, _)| shown(f))
            .map(|(_, v)| v)
            .collect();
        Ok(json!({ "machines": machines, "endpoints": endpoints }))
    })
    .await;
    match res {
        Ok(v) => json_ok(v),
        Err(r) => r,
    }
}

// ---- sessions ------------------------------------------------------------------------------

/// The endpoints `(factory, name)` a runner token serves, or a 403 for anything else.
type Endpoints = Vec<(String, String)>;

fn runner_names(req: &Request) -> Result<(String, Endpoints), Response> {
    match caller(req) {
        Caller::Runner { hash, endpoints } => Ok((hash, endpoints.into_iter().map(|(f, n, _)| (f, n)).collect())),
        Caller::Operator { .. } | Caller::Service => Err(forbidden("this operation takes a runner token")),
    }
}

/// A session may be touched only by a token bound to its factory and runner (`host` for none).
fn check_session_runner(tx: &rusqlite::Transaction, session: &str, names: &Endpoints) -> Result<(), EngineError> {
    let row: Option<(Option<String>, Option<String>)> = tx
        .query_row(
            "SELECT factory_id, runner FROM sessions WHERE id = ?1",
            [session],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((factory, runner)) = row else {
        return Err(EngineError::NotFound(format!("no session {session}")));
    };
    let factory = factory.unwrap_or_default();
    let name = runner.unwrap_or_else(|| runs::HOST_RUNNER.to_string());
    if names.iter().any(|(f, n)| *f == factory && *n == name) {
        Ok(())
    } else {
        Err(EngineError::Forbidden(format!(
            "the token is not bound to runner `{factory}/{name}`"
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
    let local = state.is_local_runner(&hash);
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
        // The machine claims for the endpoints it registered that the token still serves.
        let machine_names: Endpoints = machine_endpoints(&machine_names)
            .into_iter()
            .filter(|p| names.contains(p))
            .collect();
        if !tokens::hashes_equal(&machine_hash, &hash) {
            return Ok(Err(()));
        }
        if machine_names.is_empty() {
            // A local runner waits for a factory or runner file to serve.
            return if local {
                Ok(Ok(runs::ClaimOutcome::Empty))
            } else {
                Ok(Err(()))
            };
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
    // Phase 10: git credentials, minted now and never stored. A failure fails the attempt.
    let git = match crate::contrib::session_credentials(&state, &c.run_id, &c.factory, &c.packet, local).await {
        Ok(g) => g,
        Err(why) => {
            let (sid, lease) = (c.session_id.clone(), c.lease_id.clone());
            let reason = format!("git credentials: {why}");
            tracing::warn!("session {sid}: {reason}");
            let _ = tx(&state, move |tx, env| {
                runs::fail_claimed(tx, env, &sid, &lease, &reason)
            })
            .await;
            return json_ok(json!({ "claimed": false }));
        }
    };
    let mut c = c;
    for (k, v) in git.secrets {
        c.secrets.entry(k).or_insert(v);
    }
    let prompt = packet::render_prompt(&c.packet, &packet::nonce());
    let mut session = json!({
        "sessionId": c.session_id,
        "leaseId": c.lease_id,
        "leaseExpiresAt": runs::time(c.lease_expires_at),
        "kind": c.kind,
        "runId": c.run_id,
        "factory": c.factory,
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
    if !git.credentials.is_empty() {
        session["gitCredentials"] = Value::Array(git.credentials);
    }
    let (mut platform, capabilities) = session_platform(c.runner_spec.as_ref());
    if c.runner_spec.is_none()
        && let Some(os @ ("macos" | "windows")) = c.host_os.as_deref()
    {
        platform["os"] = json!(os);
    }
    session["platform"] = platform;
    session["capabilities"] = capabilities;
    if let Some(cloud) = c.packet.get("cloud") {
        let who = crate::oidc::Subject {
            factory: &c.factory,
            run: &c.run_id,
            stage: &c.stage,
            worker: c.packet.get("worker").and_then(Value::as_str).unwrap_or(""),
            session: &c.session_id,
            attempt: c.attempt,
            kind: &c.kind,
        };
        let now_s = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        if let Some(id) = crate::oidc::identity(&state.oidc, &state.config.api, &who, cloud, now_s) {
            session["cloudIdentity"] = id;
        }
    }
    session["packet"] = c.packet;
    json_ok(json!({ "claimed": true, "session": session }))
}

/// The platform and capabilities a session's runner file asks for (phase 8). A runner file with
/// a `platform.mac` block and no `platform.os` is macOS. Without a file, the
/// claim uses the registered host OS, with Linux as the legacy fallback.
pub(crate) fn session_platform(spec: Option<&Value>) -> (Value, Value) {
    let platform = spec.and_then(|s| s.get("platform"));
    let os = platform.and_then(|p| p.get("os")).and_then(Value::as_str).unwrap_or(
        if platform.and_then(|p| p.get("mac")).is_some() {
            "macos"
        } else {
            "linux"
        },
    );
    let mut out = json!({ "os": os });
    if let Some(arch) = platform.and_then(|p| p.get("arch")).and_then(Value::as_str) {
        out["arch"] = json!(arch);
    }
    if os == "macos"
        && let Some(v) = platform.and_then(|p| p.pointer("/mac/version"))
    {
        let v = v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string());
        out["mac"] = json!({ "version": v });
    }
    let computer_use = spec
        .and_then(|s| s.pointer("/capabilities/computerUse"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    (out, json!({ "computerUse": computer_use }))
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
    names: Endpoints,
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
struct RenewReq {
    lease_id: String,
}

/// `renewCloudIdentity`: fresh tokens for the runner that holds the session's lease.
pub async fn renew_cloud_identity(state: Arc<AppState>, req: Request) -> Response {
    let id = segment(&req, 2);
    let (_, names) = match runner_names(&req) {
        Ok(x) => x,
        Err(r) => return r,
    };
    let b: RenewReq = match body(req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    let c = match session_op(&state, id, names, move |tx, _, s| {
        runs::cloud_subject(tx, s, &b.lease_id)
    })
    .await
    {
        Ok(c) => c,
        Err(r) => return r,
    };
    let who = crate::oidc::Subject {
        factory: &c.factory,
        run: &c.run_id,
        stage: &c.stage,
        worker: &c.worker,
        session: &c.session,
        attempt: c.attempt,
        kind: &c.kind,
    };
    let now_s = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    match crate::oidc::identity(&state.oidc, &state.config.api, &who, &c.cloud, now_s) {
        Some(id) => json_ok(json!({ "cloudIdentity": id })),
        None => problem(
            StatusCode::CONFLICT,
            "the session's packet names no cloud providers",
            json!({}),
        ),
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
    let c = caller(&req);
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
    match tx(&state, move |tx, _| {
        // An operator token sees the logs of its own factories only; others are not found.
        let f: Option<Option<String>> = tx
            .query_row("SELECT factory_id FROM sessions WHERE id = ?1", [&id], |r| r.get(0))
            .optional()?;
        if !f.flatten().is_some_and(|f| c.sees(&f)) {
            return Err(EngineError::NotFound(format!("no session {id}")));
        }
        runs::session_log(tx, &id, after)
    })
    .await
    {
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
        let a = runs::submit_result(tx, env, sid, &s)?;
        let (run, kind): (String, String) =
            tx.query_row("SELECT run_id, kind FROM sessions WHERE id = ?1", [sid], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
        Ok((a, run, kind))
    })
    .await;
    match res {
        Ok((a, run, kind)) => {
            // A stored visit, or a run that reached `done`, is scored before the runner hears back.
            if kind != "scorer" {
                score_client(&state, &run).await;
            }
            json_ok(serde_json::to_value(a).unwrap())
        }
        Err(r) => r,
    }
}

// ---- runner endpoints (phase 3) ------------------------------------------------------------

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct PutEndpoint {
    provider: String,
    #[serde(default)]
    shared: Option<bool>,
    #[serde(default)]
    token_env: Option<String>,
    #[serde(default)]
    rotate_token: bool,
}

/// A runner name is a file name under `runners/`: letters, digits, `.`, `_` and `-`.
pub fn runner_name_ok(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 128
        && !n.starts_with('.')
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

pub(crate) fn env_name_ok(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 128
        && !n.starts_with(|c: char| c.is_ascii_digit())
        && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `putRunnerEndpoint`: creates or replaces the endpoint for one runner name and issues a new
/// token bound to it. The old token stops working at once. The token is in the response only.
pub async fn put_runner_endpoint(state: Arc<AppState>, req: Request) -> Response {
    let Caller::Operator { .. } = caller(&req) else {
        return forbidden("putRunnerEndpoint takes an operator token");
    };
    let ctx = factory_ctx(&req);
    let name = segment(&req, 4);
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
    if let Some(env_name) = b.token_env.as_deref().filter(|e| !env_name_ok(e)) {
        return problem(
            StatusCode::BAD_REQUEST,
            format!("`{env_name}` is not an environment variable name"),
            json!({}),
        );
    }
    // A name with no runner file is allowed, so a runner can be set up before the file lands,
    // but the response says so.
    let file = ctx.root.join("runners").join(format!("{name}.yaml"));
    let has_file = name == runs::HOST_RUNNER || file.is_file();
    let token = tokens::new_runner_token();
    let hash = tokens::hash(&token);
    let provider = b.provider.clone();
    let env_for_db = b.token_env.clone();
    let n = name.clone();
    let factory = ctx.id.clone();
    let shared = b.shared;
    let rotate = b.rotate_token;
    let res = tx(&state, move |tx, env| {
        let put = crate::db::put_runner_endpoint_tx(
            tx,
            &factory,
            &n,
            &provider,
            shared,
            &hash,
            env_for_db.as_deref(),
            rotate,
            env.now,
        )?;
        Ok((env.now, put))
    })
    .await;
    match res {
        Ok((at, put)) => {
            let mut v = json!({
                "factory": ctx.id,
                "name": name,
                "shared": put.shared,
                "provider": b.provider,
                "tokenEnv": put.env_name,
                "tokenRotated": put.rotated,
                "createdAt": runs::time(at),
                "runnerFile": has_file,
            });
            // The token is shown once, when it is new; a kept token is never shown again.
            if put.rotated {
                v["token"] = Value::String(token);
            }
            if !has_file {
                v["warning"] = Value::String(format!(
                    "runners/{name}.yaml does not exist in factory `{}`; no stage resolves to this runner yet",
                    ctx.id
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

/// Who an operator token is in `answeredBy` and `requestedBy`: `operator:` and the token's id, the
/// first 12 hex digits of its hash, as `listOperatorTokens` and the audit log show it.
fn operator_label(hash: Option<&str>) -> String {
    match hash {
        Some(hash) => format!("operator:{}", &hash[..hash.len().min(12)]),
        None => "local-admin".to_string(),
    }
}
