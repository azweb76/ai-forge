//! Benchmark endpoints (phase 7): `createBenchmarkTrial` and `listBenchmarkTrials`.

use crate::api_runs::{body, json_ok, segment, tx};
use crate::bench::{self, Plan, TrialRequest};
use crate::runs::EngineError;
use crate::server::{AppState, factory_ctx, problem};
use crate::validate::{self, Checked};
use axum::extract::Request;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::json;
use std::sync::Arc;

fn engine(e: EngineError) -> Response {
    crate::api_runs::engine_error(e)
}

pub async fn create_benchmark_trial(state: Arc<AppState>, req: Request) -> Response {
    let ctx = factory_ctx(&req);
    let suite = segment(&req, 4);
    if !ctx.enabled {
        return problem(
            StatusCode::CONFLICT,
            format!(
                "factory `{}` is disabled; enable it with putFactory to start trials",
                ctx.id
            ),
            json!({}),
        );
    }
    let request: TrialRequest = match body(req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    let root = ctx.root.clone();
    let prepared = tokio::task::spawn_blocking(move || -> Result<(Checked, Plan), EngineError> {
        let checked = validate::check(&root);
        let plan = bench::plan(&checked, &suite, &request)?;
        Ok((checked, plan))
    })
    .await;
    let (checked, plan) = match prepared {
        Ok(Ok(p)) => p,
        Ok(Err(e)) => return engine(e),
        Err(e) => {
            tracing::error!("benchmark task failed: {e}");
            return problem(
                StatusCode::INTERNAL_SERVER_ERROR,
                "validation failed unexpectedly",
                json!({}),
            );
        }
    };
    let factory = ctx.id.clone();
    let result = tx(&state, move |tx, env| bench::create(tx, env, &factory, &checked, &plan))
    .await;
    match result {
        Ok(view) => {
            let location = format!(
                "/factories/{}/runs/{}",
                view["factory"].as_str().unwrap_or_default(),
                view["run"].as_str().unwrap_or_default()
            );
            let mut r = (StatusCode::CREATED, axum::Json(view)).into_response();
            if let Ok(v) = HeaderValue::from_str(&location) {
                r.headers_mut().insert(header::LOCATION, v);
            }
            r
        }
        Err(r) => r,
    }
}

pub async fn list_benchmark_trials(state: Arc<AppState>, req: Request) -> Response {
    let ctx = factory_ctx(&req);
    let suite = segment(&req, 4);
    let factory = ctx.id.clone();
    match tx(&state, move |tx, env| bench::list(tx, &factory, &suite, env.now)).await {
        Ok(v) => json_ok(v),
        Err(r) => r,
    }
}
