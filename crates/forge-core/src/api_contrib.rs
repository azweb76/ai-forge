//! Handlers for code hosts and contributions (phase 10).

use crate::api_runs::{body, caller, json_ok, query, segment, tx};
use crate::codehost::Api;
use crate::hosts::{self, HostSpec};
use crate::runs::EngineError;
use crate::server::{AppState, factory_ctx, problem};
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use rusqlite::params;
use serde_json::{Value, json};
use std::sync::Arc;

/// `listCodeHosts`: the registry, then the built-in hosts it does not replace.
pub async fn list_code_hosts(state: Arc<AppState>, _req: Request) -> Response {
    match tx(&state, |tx, _| Ok(hosts::all(tx, None)?)).await {
        Ok(list) => json_ok(json!({ "hosts": list.iter().map(hosts::Host::view).collect::<Vec<_>>() })),
        Err(r) => r,
    }
}

/// `putCodeHost`: adds or replaces a host, then checks its credential once and reports it.
pub async fn put_code_host(state: Arc<AppState>, req: Request) -> Response {
    let host = segment(&req, 2).to_ascii_lowercase();
    let spec: HostSpec = match body(req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    let bad = hosts::check_spec(&host, &spec);
    if !bad.is_empty() {
        return problem(StatusCode::BAD_REQUEST, bad.join("; "), json!({ "problems": bad }));
    }
    let h = host.clone();
    let s = spec.clone();
    let created = match tx(&state, move |tx, env| Ok(hosts::put(tx, &h, &s, env.now)?)).await {
        Ok(c) => c,
        Err(r) => return r,
    };
    let row = hosts::Host {
        host: host.clone(),
        spec,
        source: "registry",
    };
    let st = state.clone();
    let secrets = move |n: &str| st.secret(n);
    let api = Api {
        http: crate::contrib::http(),
        host: &row,
        secrets: &secrets,
    };
    let check = api.check().await;
    let mut v = row.view();
    v["check"] = check;
    let status = if created { StatusCode::CREATED } else { StatusCode::OK };
    (status, axum::Json(v)).into_response()
}

/// `deleteCodeHost`: refused while a run that is not finished has a contribution on it.
pub async fn delete_code_host(state: Arc<AppState>, req: Request) -> Response {
    let host = segment(&req, 2).to_ascii_lowercase();
    let res = tx(&state, move |tx, _| {
        let busy: i64 = tx.query_row(
            "SELECT COUNT(*) FROM contributions c JOIN runs r ON r.id = c.run_id
             WHERE c.host = ?1 AND r.status IN ('running', 'gated')",
            [&host],
            |r| r.get(0),
        )?;
        if busy > 0 {
            return Err(EngineError::Conflict(format!(
                "{busy} open run(s) contribute through {host}; cancel or finish them first"
            )));
        }
        let n = tx.execute("DELETE FROM code_hosts WHERE host = ?1", [&host])?;
        if n == 0 {
            return Err(EngineError::NotFound(format!(
                "no code host `{host}` in the registry (built-in hosts cannot be deleted)"
            )));
        }
        Ok(json!({ "host": host, "deleted": true }))
    })
    .await;
    match res {
        Ok(v) => json_ok(v),
        Err(r) => r,
    }
}

/// `listContributions`: newest first, filtered by `state` and `repository` (`host/owner/name`).
pub async fn list_contributions(state: Arc<AppState>, req: Request) -> Response {
    let factory = factory_ctx(&req).id;
    let st = query(&req, "state");
    let repo = query(&req, "repository").map(|r| r.replace("%2F", "/").replace("%2f", "/"));
    let limit: i64 = query(&req, "limit")
        .and_then(|l| l.parse().ok())
        .unwrap_or(100)
        .clamp(1, 500);
    if let Some(s) = &st
        && !["preparing", "pushed", "open", "changes_requested", "merged", "closed"].contains(&s.as_str())
    {
        return problem(
            StatusCode::BAD_REQUEST,
            format!("`{s}` is not a contribution state"),
            json!({}),
        );
    }
    let id = match repo.as_deref().map(hosts::parse_path) {
        None => None,
        Some(Ok(id)) => Some(id),
        Some(Err(e)) => return problem(StatusCode::BAD_REQUEST, e, json!({})),
    };
    let res = tx(&state, move |tx, _| {
        // A repository a finished run never pushed to is not a contribution worth listing.
        let mut sql = format!(
            "SELECT {} FROM contributions WHERE factory_id = ?1
               AND (head_commit IS NOT NULL OR run_id IN (SELECT id FROM runs WHERE status IN ('running', 'gated')))",
            crate::contrib::COLS
        );
        let mut args: Vec<Box<dyn rusqlite::ToSql>> = vec![Box::new(factory)];
        if let Some(s) = st {
            args.push(Box::new(s));
            sql.push_str(&format!(" AND state = ?{}", args.len()));
        }
        if let Some(id) = id {
            args.push(Box::new(id.host));
            sql.push_str(&format!(" AND host = ?{}", args.len()));
            args.push(Box::new(id.owner));
            sql.push_str(&format!(" AND owner = ?{}", args.len()));
            args.push(Box::new(id.name));
            sql.push_str(&format!(" AND name = ?{}", args.len()));
        }
        sql.push_str(&format!(" ORDER BY created_at DESC, id DESC LIMIT {limit}"));
        let mut q = tx.prepare(&sql)?;
        let refs: Vec<&dyn rusqlite::ToSql> = args.iter().map(|b| b.as_ref()).collect();
        let list: Vec<Value> = q
            .query_map(refs.as_slice(), crate::contrib::view)?
            .collect::<Result<_, _>>()?;
        Ok(json!({ "contributions": list }))
    })
    .await;
    match res {
        Ok(v) => json_ok(v),
        Err(r) => r,
    }
}

/// `getContribution`: one contribution with its run's status.
pub async fn get_contribution(state: Arc<AppState>, req: Request) -> Response {
    let factory = factory_ctx(&req).id;
    let id = segment(&req, 4);
    let _ = caller(&req);
    let res = tx(&state, move |tx, _| {
        let mut v = tx
            .query_row(
                &format!(
                    "SELECT {} FROM contributions WHERE id = ?1 AND factory_id = ?2",
                    crate::contrib::COLS
                ),
                params![id, factory],
                crate::contrib::view,
            )
            .map_err(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => {
                    EngineError::NotFound(format!("no contribution {id} in factory `{factory}`"))
                }
                e => e.into(),
            })?;
        let run = v["runId"].as_str().unwrap_or_default().to_string();
        let (status, intent): (String, String) =
            tx.query_row("SELECT status, intent FROM runs WHERE id = ?1", [&run], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
        v["run"] = json!({ "id": run, "status": status, "intent": crate::runs::truncate(&intent, 500) });
        Ok(v)
    })
    .await;
    match res {
        Ok(v) => json_ok(v),
        Err(r) => r,
    }
}
