//! The audit log (phase 11): one row for every write made through the API, and
//! `listAuditEvents`.
//!
//! A row says who (the token id), what (the operation, method and path), which factory and
//! resource, the status code, and when. Bodies are never stored, since they can carry prompts and
//! argv. Runner calls (claims, heartbeats, logs) are not recorded, and neither is the scorer
//! client's `scoreRun`, which runs for every stored visit.

use crate::api_doc::Operation;
use crate::api_runs::{caller, json_ok, query, segment, tx};
use crate::runs;
use crate::server::{AppState, Caller, problem};
use axum::extract::Request;
use axum::http::{Method, StatusCode};
use axum::response::Response;
use rusqlite::params;
use serde_json::{Value, json};
use std::sync::Arc;

/// A write about to run, recorded once its status is known.
pub struct Pending {
    token: String,
    operation: String,
    method: String,
    path: String,
    factory: Option<String>,
    resource: Option<String>,
}

impl Pending {
    /// The row for `req`, or `None` for a read, a runner call, or a call with no caller.
    pub fn of(op: &Operation, req: &Request) -> Option<Pending> {
        // Reads, and `validateFactory`, which checks the tree and changes nothing.
        if matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS) || op.id == "validateFactory" {
            return None;
        }
        let token = match req.extensions().get::<Caller>()? {
            Caller::Operator { hash: Some(hash), .. } => hash[..hash.len().min(12)].to_string(),
            Caller::Operator { hash: None, .. } => "local-admin".to_string(),
            Caller::Service if op.id == "scoreRun" => return None,
            Caller::Service => "service".to_string(),
            Caller::Runner { .. } => return None,
        };
        let path = req.uri().path().to_string();
        let (factory, resource) = if op.path.starts_with("/factories/{factory}") {
            let f = segment(req, 2);
            let n = path.split('/').count();
            let rest: Vec<String> = (3..n).map(|i| segment(req, i)).collect();
            let resource = match rest.first().map(String::as_str) {
                Some("tree") => rest.get(1).cloned(),
                Some(_) => Some(rest.join("/")),
                None => None,
            };
            (Some(f), resource)
        } else {
            let rest = path.trim_start_matches('/').to_string();
            (None, (!rest.is_empty()).then_some(rest))
        };
        Some(Pending {
            token,
            operation: op.id.clone(),
            method: req.method().as_str().to_string(),
            path,
            factory,
            resource,
        })
    }

    pub async fn record(self, state: &Arc<AppState>, status: u16) {
        let st = state.clone();
        let res = tokio::task::spawn_blocking(move || {
            let now = st.now();
            st.db().conn().execute(
                "INSERT INTO audit_events (token_id, operation_id, method, path, factory_id, resource, status, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    self.token,
                    self.operation,
                    self.method,
                    self.path,
                    self.factory,
                    self.resource,
                    status,
                    now
                ],
            )
        })
        .await;
        match res {
            Ok(Ok(_)) => {}
            Ok(Err(e)) => tracing::error!("audit: {e}"),
            Err(e) => tracing::error!("audit task: {e}"),
        }
    }
}

/// Parses an RFC 3339 time or Unix milliseconds from a query value.
pub fn parse_since(v: &str) -> Option<i64> {
    let v = v
        .replace("%3A", ":")
        .replace("%3a", ":")
        .replace("%2B", "+")
        .replace("%2b", "+");
    if let Ok(ms) = v.parse::<i64>() {
        return Some(ms);
    }
    chrono::DateTime::parse_from_rfc3339(&v)
        .ok()
        .map(|d| d.timestamp_millis())
}

/// A `limit` query value, from 1 to `max`, else `default`.
pub fn parse_limit(req: &Request, default: i64, max: i64) -> i64 {
    query(req, "limit")
        .and_then(|v| v.parse::<i64>().ok())
        .filter(|n| *n > 0)
        .map(|n| n.min(max))
        .unwrap_or(default)
}

/// `listAuditEvents`: newest first. The admin token sees every row; an operator token sees the
/// rows of its own factories.
pub async fn list_audit_events(state: Arc<AppState>, req: Request) -> Response {
    let c = caller(&req);
    let factory = query(&req, "factory").filter(|f| !f.is_empty());
    if let Some(f) = &factory
        && !c.sees(f)
    {
        return problem(StatusCode::NOT_FOUND, format!("no factory `{f}`"), json!({}));
    }
    let since = query(&req, "since").and_then(|v| parse_since(&v)).unwrap_or(0);
    let cursor = query(&req, "cursor")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(i64::MAX);
    let limit = parse_limit(&req, 100, 500);
    let res = tx(&state, move |tx, _| {
        let mut st = tx.prepare(
            "SELECT id, token_id, operation_id, method, path, factory_id, resource, status, created_at
             FROM audit_events
             WHERE id < ?1 AND created_at >= ?2 AND (?3 IS NULL OR factory_id = ?3)
             ORDER BY id DESC",
        )?;
        let rows = st.query_map(params![cursor, since, factory], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, i64>(7)?,
                r.get::<_, i64>(8)?,
            ))
        })?;
        let mut events = Vec::new();
        let mut next = None;
        for row in rows {
            let (id, token, op, method, path, f, resource, status, at) = row?;
            // An operator sees only rows of its factories, never forge-wide ones.
            let visible = match (&c, &f) {
                (Caller::Operator { factories: None, .. }, _) => true,
                (_, Some(f)) => c.sees(f),
                _ => false,
            };
            if !visible {
                continue;
            }
            if events.len() as i64 == limit {
                next = Some(events.last().and_then(|e: &Value| e["id"].as_i64()).unwrap_or(id));
                break;
            }
            let mut e = json!({
                "id": id,
                "tokenId": token,
                "operationId": op,
                "method": method,
                "path": path,
                "status": status,
                "createdAt": runs::time(at),
            });
            if let Some(f) = f {
                e["factory"] = json!(f);
            }
            if let Some(r) = resource {
                e["resource"] = json!(r);
            }
            events.push(e);
        }
        let mut out = json!({ "events": events });
        if let Some(n) = next {
            out["nextCursor"] = json!(n.to_string());
        }
        Ok(out)
    })
    .await;
    match res {
        Ok(v) => json_ok(v),
        Err(r) => r,
    }
}
