//! Handlers for intake (phase 5): webhook deliveries, provider events, and the delivery log.
//!
//! Each factory has its own URLs, `/factories/{factory}/webhooks/{name}` and
//! `/factories/{factory}/providers/{provider}/events`, checked with that factory's secrets, so a
//! delivery reaches only the factory it names. Every authenticated delivery gets a row in
//! `webhook_deliveries`, whether it opened a run or not.

use crate::api_runs::{body_bytes, json_ok, query, segment, tx};
use crate::intake::{self, Event, Incoming, Refused, Verdict};
use crate::runs::{self, EngineError, Origin};
use crate::server::{AppState, factory_ctx, problem};
use crate::validate::{self, Checked};
use crate::{factories, scheduler};
use axum::extract::Request;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use rusqlite::{OptionalExtension, params};
use serde_json::{Map, Value, json};
use std::path::PathBuf;
use std::sync::Arc;

// ---- automations ---------------------------------------------------------------------------

/// The automations of a checked tree, as `(id, frontmatter)`, in file order.
fn automations(checked: &Checked) -> Vec<(String, Value)> {
    checked
        .tree
        .automations
        .iter()
        .filter_map(|a| Some((a.id.clone(), a.data.as_ref()?.front.value.clone())))
        .collect()
}

/// The origin for a run of automation `name`, before its trigger is filled in.
fn origin_for(checked: &Checked, name: &str) -> Option<Origin> {
    let a = checked.tree.automations.iter().find(|a| a.id == name)?;
    let md = a.data.as_ref()?;
    Some(Origin {
        automation: a.id.clone(),
        prompt: md.body.trim().to_string(),
        front: md.front.value.clone(),
        ..Origin::default()
    })
}

/// For `createRun` with `automation`: the run's origin, or the answer to send instead.
pub(crate) fn create_run_origin(
    checked: &Checked,
    req: &runs::CreateRun,
    service: bool,
) -> Result<Option<Origin>, Response> {
    let Some(name) = req.automation.as_deref() else {
        if req.schedule.is_some() {
            return Err(problem(StatusCode::BAD_REQUEST, "schedule needs automation", json!({})));
        }
        return Ok(None);
    };
    let Some(mut origin) = origin_for(checked, name) else {
        return Err(problem(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("no automation `{name}` in automations/, or its file does not parse"),
            json!({ "diagnostics": [{
                "severity": "error", "rule": "automation-missing", "file": format!("automations/{name}/automation.md"),
                "pointer": "", "message": format!("there is no automation `{name}`"),
            }]}),
        ));
    };
    if origin.front.get("enabled").and_then(Value::as_bool) == Some(false) {
        return Err(problem(
            StatusCode::CONFLICT,
            format!("automation `{name}` is disabled; set enabled: true to run it"),
            json!({}),
        ));
    }
    match req.schedule.as_deref() {
        Some(label) => {
            if !service {
                return Err(problem(
                    StatusCode::FORBIDDEN,
                    "only Forge's scheduler sets schedule; leave it out to run the automation now",
                    json!({}),
                ));
            }
            let known = origin
                .front
                .get("triggers")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .any(|t| scheduler::is_schedule(t) && scheduler::label(t).as_deref() == Some(label));
            if !known {
                return Err(problem(
                    StatusCode::CONFLICT,
                    format!("automation `{name}` has no schedule `{label}`"),
                    json!({}),
                ));
            }
            origin.kind = "schedule".into();
            origin.provider = Some("schedule".into());
            origin.event = Some("cron_fired".into());
            origin.schedule = Some(label.to_string());
        }
        None => origin.kind = "manual".into(),
    }
    Ok(Some(origin))
}

// ---- deliveries ----------------------------------------------------------------------------

/// The factory a delivery URL names, if it exists and is not removed.
fn factory_row(state: &AppState, id: &str) -> Option<(String, PathBuf, bool)> {
    if !factories::id_ok(id) {
        return None;
    }
    let row = state.db().factory(id).ok().flatten()?;
    row.removed_at
        .is_none()
        .then(|| (row.id, PathBuf::from(row.source), row.enabled))
}

fn not_found(m: impl Into<String>) -> Response {
    problem(StatusCode::NOT_FOUND, m, json!({}))
}

fn refused(state: &AppState, op: &str, factory: &str, source: &str, r: Refused) -> Response {
    state.record_refusal(crate::fleet::Refusal {
        factory: factory.to_string(),
        source_kind: if op == "ingestWebhook" { "webhook" } else { "provider" },
        source: source.to_string(),
        reason: if matches!(r, Refused::Credential(_)) {
            "credential"
        } else {
            "setup"
        },
        at: state.now(),
    });
    let detail = match r {
        Refused::Credential(why) => {
            tracing::info!("{op}: refused a delivery for {factory}/{source}: {why}");
            why
        }
        Refused::Setup(why) => {
            tracing::warn!("{op}: {factory}/{source} cannot check deliveries: {why}");
            "this endpoint cannot check deliveries yet; see forge serve's log".to_string()
        }
    };
    let mut r = problem(StatusCode::UNAUTHORIZED, detail, json!({ "operationId": op }));
    r.headers_mut().insert(
        axum::http::header::WWW_AUTHENTICATE,
        axum::http::HeaderValue::from_static("Signature"),
    );
    r
}

/// A delivery that passed its credential check.
struct Delivery {
    factory: String,
    factory_enabled: bool,
    /// `webhook` or `provider`.
    source_kind: &'static str,
    /// The webhook's name, or the provider.
    source: String,
    /// Whether the webhook file says `enabled: false`.
    source_disabled: bool,
    provider: String,
    event: String,
    /// Whether Forge dispatches this event.
    supported: bool,
    delivery_id: Option<String>,
    payload: Value,
    checked: Checked,
    /// Set when the delivery moved one of Forge's contributions (phase 10).
    tracked: Option<String>,
}

/// The repositories a delivery names for an automation with `x-forge.repository: delivery`
/// (phase 10): a GitHub issue's own repository, or a Jira or Linear issue's `repo:` and mapped
/// labels. `Ok(None)` when the delivery names none.
fn delivery_repos(provider: &str, payload: &Value, front: &Value) -> Result<Option<Vec<crate::hosts::Target>>, String> {
    let ids: Vec<Result<crate::hosts::RepoId, String>> = match provider {
        "github" => match payload.pointer("/repository/html_url").and_then(Value::as_str) {
            Some(u) => vec![crate::hosts::parse_url(u)],
            None => Vec::new(),
        },
        "jira" | "linear" => {
            let labels: Vec<String> = match provider {
                "jira" => payload
                    .pointer("/issue/fields/labels")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect(),
                _ => payload
                    .pointer("/data/labels")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|l| l.get("name").and_then(Value::as_str).or(l.as_str()))
                    .map(str::to_string)
                    .collect(),
            };
            crate::hosts::repos_from_labels(front, &labels)
        }
        _ => Vec::new(),
    };
    if ids.is_empty() {
        return Ok(None);
    }
    let mut out = Vec::new();
    for id in ids {
        let id = id?;
        out.push(crate::hosts::Target {
            host: Some(id.host),
            owner: Some(id.owner),
            name: Some(id.name),
            ..Default::default()
        });
    }
    Ok(Some(out))
}

/// Whether a run has somewhere to work when its delivery names no repository: the automation's
/// `requiredRepos`, or a repository the factory lists that is not deferred.
fn has_fallback(front: &Value, factory: Option<&Value>) -> bool {
    front
        .get("requiredRepos")
        .and_then(Value::as_array)
        .is_some_and(|a| !a.is_empty())
        || factory
            .and_then(|f| f.get("repositories"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .any(|r| !r.get("deferred").and_then(Value::as_bool).unwrap_or(false))
}

/// Records a delivery and opens a run for each enabled automation whose filter matches.
fn dispatch(tx: &rusqlite::Transaction, env: &runs::Env, d: &Delivery) -> Result<Value, EngineError> {
    let id = runs::new_id("dlv");
    let event = Event {
        provider: &d.provider,
        event: &d.event,
        webhook: (d.source_kind == "webhook").then_some(d.source.as_str()),
        payload: &d.payload,
    };
    let title = event.title();
    let record = |status: &str,
                  duplicate: bool,
                  detail: Option<String>,
                  matches: &[Value],
                  run_ids: &[String]|
     -> Result<Value, EngineError> {
        tx.execute(
            "INSERT INTO webhook_deliveries (id, factory_id, source_kind, source, event, delivery_id, duplicate,
                                             status, detail, title, matches, run_ids, received_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                id,
                d.factory,
                d.source_kind,
                d.source,
                d.event,
                d.delivery_id,
                duplicate,
                status,
                detail,
                title,
                Value::Array(matches.to_vec()).to_string(),
                json!(run_ids).to_string(),
                env.now
            ],
        )?;
        let mut out = Map::new();
        out.insert("id".into(), json!(id));
        out.insert("status".into(), json!(status));
        out.insert("duplicate".into(), json!(duplicate));
        out.insert("runs".into(), json!(run_ids));
        if let Some(detail) = detail {
            out.insert("detail".into(), json!(detail));
        }
        Ok(Value::Object(out))
    };

    if let Some(key) = &d.delivery_id {
        let first: Option<(String, String)> = tx
            .query_row(
                "SELECT id, run_ids FROM webhook_deliveries WHERE factory_id = ?1 AND source_kind = ?2 AND source = ?3
                 AND delivery_id = ?4 AND duplicate = 0 ORDER BY received_at LIMIT 1",
                params![d.factory, d.source_kind, d.source, key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((first, runs)) = first {
            let runs: Vec<String> = serde_json::from_str(&runs).unwrap_or_default();
            return record(
                "duplicate",
                true,
                Some(format!("delivery id `{key}` was received before, as {first}")),
                &[],
                &runs,
            );
        }
    }
    if let Some(t) = &d.tracked {
        return record("tracked", false, Some(t.clone()), &[], &[]);
    }
    if !d.supported {
        return record(
            "unsupported",
            false,
            Some(format!(
                "Forge does not dispatch {} `{}` events yet",
                d.provider, d.event
            )),
            &[],
            &[],
        );
    }
    let verdicts = intake::verdicts(&event, &automations(&d.checked));
    let mut matches: Vec<Value> = verdicts.iter().map(Verdict::to_json).collect();
    let why_not = if !d.factory_enabled {
        Some(format!("factory `{}` is disabled", d.factory))
    } else if d.source_disabled {
        Some(format!("webhook `{}` is disabled", d.source))
    } else {
        None
    };
    if let Some(why) = why_not {
        return record("disabled", false, Some(why), &matches, &[]);
    }
    let mut run_ids = Vec::new();
    let mut failures = Vec::new();
    let mut no_repo = Vec::new();
    for (i, v) in verdicts.iter().enumerate() {
        if !(v.matched && v.enabled) {
            continue;
        }
        let Some(mut origin) = origin_for(&d.checked, &v.automation) else {
            continue;
        };
        origin.kind = d.source_kind.into();
        origin.provider = Some(d.provider.clone());
        origin.event = Some(d.event.clone());
        origin.webhook = (d.source_kind == "webhook").then(|| d.source.clone());
        origin.delivery = Some(id.clone());
        origin.materials = Some(intake::materials(&event, d.delivery_id.as_deref(), v));
        let intent = format!(
            "Automation `{}` received {} `{}`{}.",
            v.automation,
            d.provider,
            d.event,
            title.as_deref().map(|t| format!(": {t}")).unwrap_or_default()
        );
        // Phase 10: `x-forge.repository: delivery` targets the repository the delivery names.
        let mut repositories = Vec::new();
        if origin.front.pointer("/x-forge/repository").and_then(Value::as_str) == Some("delivery") {
            match delivery_repos(&d.provider, &d.payload, &origin.front) {
                Ok(Some(r)) => repositories = r,
                Ok(None) if has_fallback(&origin.front, d.checked.tree.factory_value()) => {}
                Ok(None) => {
                    let why = "the delivery names no repository, and neither the automation's requiredRepos nor the factory's repositories give one";
                    matches[i]["error"] = json!(why);
                    no_repo.push(format!("{}: {why}", v.automation));
                    continue;
                }
                Err(e) => {
                    matches[i]["error"] = json!(e);
                    failures.push(format!("{}: {e}", v.automation));
                    continue;
                }
            }
        }
        let req = runs::CreateRun {
            intent: runs::truncate(&intent, 4000),
            repositories,
            automation: Some(v.automation.clone()),
            schedule: None,
        };
        match runs::create_run(tx, env, &d.factory, &d.checked, &req, Some(origin)) {
            Ok(run) => {
                matches[i]["run"] = json!(run);
                run_ids.push(run);
            }
            Err(EngineError::Db(e)) => return Err(EngineError::Db(e)),
            Err(e) => {
                let why = match &e {
                    EngineError::Unprocessable(m, diags) => {
                        let first = diags.first().map(|d| format!(": {}", d.message)).unwrap_or_default();
                        format!("{m}{first}")
                    }
                    other => other.to_string(),
                };
                matches[i]["error"] = json!(why);
                failures.push(format!("{}: {why}", v.automation));
            }
        }
    }
    let (status, detail) = if !run_ids.is_empty() {
        ("dispatched", (!failures.is_empty()).then(|| failures.join("; ")))
    } else if !failures.is_empty() {
        ("failed", Some(failures.join("; ")))
    } else if !no_repo.is_empty() {
        ("no-repository", Some(no_repo.join("; ")))
    } else if verdicts.iter().any(|v| v.matched && !v.enabled) {
        (
            "disabled",
            Some("the automation whose filter matched is disabled".to_string()),
        )
    } else {
        (
            "no-match",
            Some(if matches.is_empty() {
                format!("no automation has a {} `{}` trigger", d.provider, d.event)
            } else {
                "no enabled automation's filter matched".to_string()
            }),
        )
    };
    record(status, false, detail, &matches, &run_ids)
}

async fn accept(state: &Arc<AppState>, d: Delivery) -> Response {
    match tx(state, move |tx, env| dispatch(tx, env, &d)).await {
        Ok(v) => (StatusCode::ACCEPTED, axum::Json(v)).into_response(),
        Err(r) => r,
    }
}

async fn check(root: PathBuf) -> Option<Checked> {
    tokio::task::spawn_blocking(move || validate::check(&root)).await.ok()
}

fn now_seconds(state: &AppState) -> i64 {
    state.now().div_euclid(1000)
}

fn payload(bytes: &[u8]) -> Result<Value, Response> {
    serde_json::from_slice(bytes).map_err(|e| {
        problem(
            StatusCode::BAD_REQUEST,
            format!("the delivery body is not JSON: {e}"),
            json!({}),
        )
    })
}

/// `POST /factories/{factory}/webhooks/{name}`.
pub async fn ingest_webhook(state: Arc<AppState>, req: Request) -> Response {
    const OP: &str = "ingestWebhook";
    let factory = segment(&req, 2);
    let name = segment(&req, 4);
    let Some((factory, root, enabled)) = factory_row(&state, &factory) else {
        return not_found(format!("no factory `{factory}`"));
    };
    let query = req.uri().query().map(str::to_string);
    let headers: HeaderMap = req.headers().clone();
    let bytes = match body_bytes(req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    let Some(checked) = check(root).await else {
        return problem(
            StatusCode::INTERNAL_SERVER_ERROR,
            "validation failed unexpectedly",
            json!({}),
        );
    };
    let Some(doc) = checked
        .tree
        .webhooks
        .iter()
        .find(|w| w.id == name)
        .and_then(|w| w.data.as_ref())
        .map(|d| d.value.clone())
    else {
        return not_found(format!("factory `{factory}` has no webhook `{name}`"));
    };
    let secret = doc
        .get("secretName")
        .and_then(Value::as_str)
        .and_then(|n| state.secret(n));
    let inc = Incoming {
        headers: &headers,
        query: query.as_deref(),
        body: &bytes,
        now: now_seconds(&state),
    };
    if let Err(r) = intake::check_webhook(&doc, secret.as_deref(), &inc) {
        return refused(&state, OP, &factory, &name, r);
    }
    let payload = match payload(&bytes) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let delivery_id = intake::delivery_id(&headers, doc.get("deliveryIdHeader").and_then(Value::as_str));
    let d = Delivery {
        factory,
        factory_enabled: enabled,
        source_kind: "webhook",
        source: name,
        source_disabled: doc.get("enabled").and_then(Value::as_bool) == Some(false),
        provider: "webhook".into(),
        event: "received".into(),
        supported: true,
        delivery_id,
        payload,
        checked,
        tracked: None,
    };
    accept(&state, d).await
}

/// `POST /factories/{factory}/providers/{provider}/events`.
pub async fn ingest_provider_event(state: Arc<AppState>, req: Request) -> Response {
    const OP: &str = "ingestProviderEvent";
    let factory = segment(&req, 2);
    let provider = segment(&req, 4);
    let Some((factory, root, enabled)) = factory_row(&state, &factory) else {
        return not_found(format!("no factory `{factory}`"));
    };
    if !intake::EVENT_PROVIDERS.contains(&provider.as_str()) {
        return not_found(format!(
            "Forge takes provider events from {}, not `{provider}`; use a webhook for other senders",
            intake::EVENT_PROVIDERS.join(", ")
        ));
    }
    let headers: HeaderMap = req.headers().clone();
    // Slack sends slash commands and interactions as signed forms; every other delivery is JSON.
    let form = provider == "slack" && crate::api_runs::is_form(&headers);
    let bytes = match if form {
        crate::api_runs::form_bytes(req).await
    } else {
        body_bytes(req).await
    } {
        Ok(b) => b,
        Err(r) => return r,
    };
    let Some(checked) = check(root).await else {
        return problem(
            StatusCode::INTERNAL_SERVER_ERROR,
            "validation failed unexpectedly",
            json!({}),
        );
    };
    // Phase 8: Slack, Linear and Jira are integrations the factory opts into. GitHub and GitLab
    // are code hosts, which need only their secret.
    if !matches!(provider.as_str(), "github" | "gitlab") {
        let listed = checked
            .tree
            .factory_value()
            .and_then(|f| f.get("integrations"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .any(|i| i.get("type").and_then(Value::as_str) == Some(provider.as_str()));
        if !listed {
            return not_found(format!(
                "factory.yaml does not list `{provider}` under integrations, so this factory takes no {provider} events"
            ));
        }
    }
    let secret_name = checked
        .tree
        .factory_value()
        .and_then(|f| f.pointer(&format!("/x-forge/providers/{provider}/secretName")))
        .and_then(Value::as_str)
        .map(str::to_string);
    let Some(secret_name) = secret_name else {
        return refused(
            &state,
            OP,
            &factory,
            &provider,
            Refused::Setup(format!("factory.yaml has no x-forge.providers.{provider}.secretName")),
        );
    };
    let inc = Incoming {
        headers: &headers,
        query: None,
        body: &bytes,
        now: now_seconds(&state),
    };
    let secret = state.secret(&secret_name).filter(|s| !s.is_empty());
    let Some(secret) = secret else {
        return refused(
            &state,
            OP,
            &factory,
            &provider,
            Refused::Setup(format!(
                "the secret `{secret_name}` is not set in forge serve's environment"
            )),
        );
    };
    if let Err(r) = intake::check_provider(&provider, &secret, &inc) {
        return refused(&state, OP, &factory, &provider, r);
    }
    let payload = if form {
        match intake::slack_form(&bytes) {
            Ok(p) => p,
            Err(e) => return problem(StatusCode::BAD_REQUEST, e, json!({})),
        }
    } else {
        match payload(&bytes) {
            Ok(p) => p,
            Err(r) => return r,
        }
    };
    let (event, supported, delivery_id) = match intake::provider_delivery(&provider, &headers, &payload) {
        Ok(intake::ProviderDelivery::Handshake(body)) => {
            // GitHub's ping is acknowledged like a delivery; Slack's challenge must come back as 200.
            let status = if provider == "github" {
                StatusCode::ACCEPTED
            } else {
                StatusCode::OK
            };
            return (status, axum::Json(body)).into_response();
        }
        Ok(intake::ProviderDelivery::Event {
            event,
            supported,
            delivery_id,
        }) => (event, supported, delivery_id),
        Err(e) => return problem(StatusCode::BAD_REQUEST, e, json!({})),
    };
    // Phase 10: a pull request event for one of Forge's own contributions moves it.
    let tracked = if provider == "github" {
        crate::contrib::on_github_event(&state, &event, &payload).await
    } else {
        None
    };
    let d = Delivery {
        factory,
        factory_enabled: enabled,
        source_kind: "provider",
        source: provider.clone(),
        source_disabled: false,
        provider,
        event,
        supported,
        delivery_id,
        payload,
        checked,
        tracked,
    };
    let slash = d.event == "slash_command";
    let resp = accept(&state, d).await;
    if !form || resp.status() != StatusCode::ACCEPTED {
        return resp;
    }
    // Slack wants 200 within three seconds, and shows a slash command's answer to the person
    // who typed it.
    let body = axum::body::to_bytes(resp.into_body(), MAX_ANSWER)
        .await
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .unwrap_or_else(|| json!({}));
    let mut answer = body.as_object().cloned().unwrap_or_default();
    if slash {
        let runs = body["runs"].as_array().map(Vec::len).unwrap_or(0);
        let text = match (body["status"].as_str(), runs) {
            (Some("duplicate"), _) => "Forge already has this command.".to_string(),
            (_, 0) => "Forge took the command; no automation started a run for it.".to_string(),
            (_, 1) => "Forge started a run for it.".to_string(),
            (_, n) => format!("Forge started {n} runs for it."),
        };
        answer.insert("response_type".into(), json!("ephemeral"));
        answer.insert("text".into(), json!(text));
    }
    (StatusCode::OK, axum::Json(Value::Object(answer))).into_response()
}

/// The most of an intake answer re-read to answer Slack.
const MAX_ANSWER: usize = 64 * 1024;

// ---- the delivery log ----------------------------------------------------------------------

pub(crate) const DELIVERY_COLS: &str =
    "id, factory_id, source_kind, source, event, delivery_id, duplicate, status, detail, title,
                             matches, run_ids, received_at";

pub(crate) fn delivery_view(r: &rusqlite::Row, full: bool) -> rusqlite::Result<Value> {
    let mut m = Map::new();
    m.insert("id".into(), json!(r.get::<_, String>(0)?));
    m.insert("factory".into(), json!(r.get::<_, String>(1)?));
    m.insert("sourceKind".into(), json!(r.get::<_, String>(2)?));
    m.insert("source".into(), json!(r.get::<_, String>(3)?));
    m.insert("event".into(), json!(r.get::<_, String>(4)?));
    if let Some(d) = r.get::<_, Option<String>>(5)? {
        m.insert("deliveryId".into(), json!(d));
    }
    m.insert("duplicate".into(), json!(r.get::<_, bool>(6)?));
    m.insert("status".into(), json!(r.get::<_, String>(7)?));
    if let Some(d) = r.get::<_, Option<String>>(8)? {
        m.insert("detail".into(), json!(d));
    }
    if let Some(t) = r.get::<_, Option<String>>(9)? {
        m.insert("title".into(), json!(t));
    }
    if full {
        let matches: String = r.get(10)?;
        m.insert("matches".into(), serde_json::from_str(&matches).unwrap_or(json!([])));
    }
    let run_ids: String = r.get(11)?;
    m.insert("runs".into(), serde_json::from_str(&run_ids).unwrap_or(json!([])));
    m.insert("receivedAt".into(), json!(runs::time(r.get(12)?)));
    Ok(Value::Object(m))
}

/// `GET /factories/{factory}/deliveries`: the newest 100.
pub async fn list_deliveries(state: Arc<AppState>, req: Request) -> Response {
    let factory = factory_ctx(&req).id;
    let source = query(&req, "source");
    let result = tx(&state, move |tx, _| {
        let mut st = tx.prepare(&format!(
            "SELECT {DELIVERY_COLS} FROM webhook_deliveries WHERE factory_id = ?1 AND (?2 IS NULL OR source = ?2)
             ORDER BY received_at DESC, rowid DESC LIMIT 100"
        ))?;
        let rows = st
            .query_map(params![factory, source], |r| delivery_view(r, false))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(json!({ "deliveries": rows }))
    })
    .await;
    match result {
        Ok(v) => json_ok(v),
        Err(r) => r,
    }
}

/// `GET /factories/{factory}/deliveries/{deliveryId}`.
pub async fn get_delivery(state: Arc<AppState>, req: Request) -> Response {
    let factory = factory_ctx(&req).id;
    let id = segment(&req, 4);
    let result = tx(&state, move |tx, _| {
        tx.query_row(
            &format!("SELECT {DELIVERY_COLS} FROM webhook_deliveries WHERE factory_id = ?1 AND id = ?2"),
            params![factory, id],
            |r| delivery_view(r, true),
        )
        .optional()?
        .ok_or_else(|| EngineError::NotFound(format!("no delivery {id} in factory `{factory}`")))
    })
    .await;
    match result {
        Ok(v) => json_ok(v),
        Err(r) => r,
    }
}
