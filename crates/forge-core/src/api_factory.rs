//! Handlers that change configuration (phase 4): `putFactoryResource` and `putExecutor`.

use crate::api_runs::{body, caller, json_ok, segment};
use crate::factory_write::{self, Preconditions, WriteError};
use crate::runs;
use crate::server::{AppState, Caller, factory_ctx, problem};
use axum::extract::Request;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PutResource {
    content: String,
}

pub(crate) fn header_text(req: &Request, name: header::HeaderName) -> Option<String> {
    req.headers()
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}

pub(crate) fn write_error(resource: &str, e: WriteError) -> Response {
    match e {
        WriteError::BadRequest(m) => problem(StatusCode::BAD_REQUEST, m, json!({})),
        WriteError::PreconditionRequired(m) => problem(StatusCode::PRECONDITION_REQUIRED, m, json!({})),
        WriteError::Precondition { message, current } => {
            let mut extra = json!({ "resource": resource });
            if let Some((etag, content)) = &current {
                extra["etag"] = json!(etag);
                extra["content"] = json!(content);
            }
            let mut r = problem(StatusCode::PRECONDITION_FAILED, message, extra);
            if let Some((etag, _)) = current
                && let Ok(v) = HeaderValue::from_str(&etag)
            {
                r.headers_mut().insert(header::ETAG, v);
            }
            r
        }
        WriteError::Invalid { message, report } => problem(
            StatusCode::UNPROCESSABLE_ENTITY,
            message,
            json!({
                "resource": resource,
                "valid": report.valid,
                "errors": report.errors,
                "warnings": report.warnings,
                "notes": report.notes,
                "diagnostics": report.diagnostics,
            }),
        ),
        WriteError::Conflict(m) => problem(StatusCode::CONFLICT, m, json!({ "resource": resource })),
        WriteError::NotFound(m) => problem(StatusCode::NOT_FOUND, m, json!({ "resource": resource })),
        WriteError::Io(m) => {
            tracing::error!("putFactoryResource {resource}: {m}");
            problem(
                StatusCode::INTERNAL_SERVER_ERROR,
                "the file could not be written",
                json!({ "resource": resource }),
            )
        }
    }
}

/// `putFactoryResource`: validates the tree with one spec file replaced, then writes the file.
pub async fn put_factory_resource(state: Arc<AppState>, req: Request) -> Response {
    let Caller::Operator { .. } = caller(&req) else {
        return problem(
            StatusCode::FORBIDDEN,
            "putFactoryResource takes an operator token",
            json!({}),
        );
    };
    let resource = segment(&req, 4);
    let root = factory_ctx(&req).root;
    let pre = Preconditions {
        if_match: header_text(&req, header::IF_MATCH),
        if_none_match: header_text(&req, header::IF_NONE_MATCH),
    };
    let b: PutResource = match body(req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    let st = state.clone();
    let res_name = resource.clone();
    let result = tokio::task::spawn_blocking(move || {
        let _one_writer = st.factory_write_lock();
        factory_write::put(&root, &res_name, &b.content, &pre)
    })
    .await;
    match result {
        Ok(Ok(w)) => {
            let status = if w.created { StatusCode::CREATED } else { StatusCode::OK };
            let mut r = (status, axum::Json(factory_write::written_json(&w))).into_response();
            if let Ok(v) = HeaderValue::from_str(&w.etag) {
                r.headers_mut().insert(header::ETAG, v);
            }
            r
        }
        Ok(Err(e)) => write_error(&resource, e),
        Err(e) => {
            tracing::error!("putFactoryResource task: {e}");
            problem(
                StatusCode::INTERNAL_SERVER_ERROR,
                "the write failed unexpectedly",
                json!({}),
            )
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PutExecutor {
    argv: Vec<String>,
}

/// A harness type, as a worker's `harness.type` names it, or `default`.
pub fn harness_name_ok(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 128
        && !n.starts_with('.')
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// Who changed an executor: the operator token's fingerprint, never the token.
pub fn operator_label(hash: Option<&str>) -> String {
    match hash {
        Some(hash) => format!("operator token {}", &hash[..hash.len().min(12)]),
        None => "local admin".to_string(),
    }
}

/// `putExecutor`: replaces the agent argv for one harness type, recording who changed it.
pub async fn put_executor(state: Arc<AppState>, req: Request) -> Response {
    let Caller::Operator { hash, .. } = caller(&req) else {
        return problem(StatusCode::FORBIDDEN, "putExecutor takes an operator token", json!({}));
    };
    let factory = factory_ctx(&req).id;
    let harness = segment(&req, 4);
    if !harness_name_ok(&harness) {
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
    let bad = |m: &str| problem(StatusCode::BAD_REQUEST, m.to_string(), json!({}));
    if b.argv.first().is_none_or(|p| p.trim().is_empty()) {
        return bad("argv needs a program as its first element");
    }
    if b.argv.len() > 64 {
        return bad("argv has more than 64 elements");
    }
    if b.argv.iter().any(|a| a.len() > 4096 || a.contains('\0')) {
        return bad("each argv element is at most 4096 characters and has no NUL");
    }
    let by = operator_label(hash.as_deref());
    let st = state.clone();
    let res = tokio::task::spawn_blocking(move || {
        let now = st.now();
        st.db()
            .put_executor_at(Some(&factory), &harness, &b.argv, &by, now)
            .map(|_| (factory, harness, b.argv, by, now))
    })
    .await;
    match res {
        Ok(Ok((factory, harness, argv, by, at))) => {
            tracing::info!("putExecutor {factory}/{harness} by {by}");
            json_ok(json!({
                "factory": factory,
                "harness": harness,
                "argv": argv,
                "updatedBy": by,
                "updatedAt": runs::time(at),
            }))
        }
        Ok(Err(e)) => {
            tracing::error!("putExecutor: {e}");
            problem(StatusCode::INTERNAL_SERVER_ERROR, "the database failed", json!({}))
        }
        Err(e) => {
            tracing::error!("putExecutor task: {e}");
            problem(
                StatusCode::INTERNAL_SERVER_ERROR,
                "the request failed unexpectedly",
                json!({}),
            )
        }
    }
}

/// Adds `source`, the file text, to every file-backed resource in a `getFactory` body.
pub fn add_sources(view: &mut Value, root: &std::path::Path) {
    fn fill(v: &mut Value, root: &std::path::Path) {
        if let Some(file) = v.get("file").and_then(Value::as_str).map(str::to_string)
            && v.get("resource").and_then(Value::as_str) != Some("blueprint")
            && let Ok(text) = crate::loader::read_inside(root, &file)
        {
            v["source"] = Value::String(text);
        }
        if let Some(tasks) = v.get_mut("tasks").and_then(Value::as_array_mut) {
            for t in tasks {
                fill(t, root);
            }
        }
    }
    if let Some(f) = view.get_mut("factory") {
        fill(f, root);
    }
    for key in [
        "workers",
        "prompts",
        "runners",
        "skills",
        "automations",
        "webhooks",
        "scorers",
        "benchmarks",
    ] {
        if let Some(items) = view.get_mut(key).and_then(Value::as_array_mut) {
            for v in items {
                fill(v, root);
            }
        }
    }
}
