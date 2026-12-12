//! Benchmark endpoints (phase 7): `createBenchmarkTrial` and `listBenchmarkTrials`.

use crate::api_runs::{body, json_ok, segment, tx};
use crate::bench::{self, Plan, TrialRequest};
use crate::runs::{EngineError, diagnostic};
use crate::server::{AppState, factory_ctx, problem};
use crate::validate::{self, Checked};
use axum::extract::Request;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

/// A configuration's `x-forge.factoryRef`, checked out apart from the factory's own tree.
struct Export {
    dir: PathBuf,
    commit: String,
}

impl Drop for Export {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn git(root: &Path, args: &[&str], index: Option<&Path>) -> Result<String, String> {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(root).args(args).stdin(Stdio::null());
    if let Some(i) = index {
        cmd.env("GIT_INDEX_FILE", i);
    }
    let out = cmd.output().map_err(|e| format!("run git: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Writes the factory directory as it is at `reference` into a new directory, without touching
/// the factory's checkout: a private index reads the commit's tree and checks it out elsewhere.
fn export(root: &Path, reference: &str, file: &str) -> Result<Export, EngineError> {
    let bad = |msg: String| {
        EngineError::Unprocessable(
            msg.clone(),
            vec![diagnostic("factory-ref", file, "/configurations", msg)],
        )
    };
    if reference.starts_with('-')
        || reference.len() > 255
        || reference
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == ':')
    {
        return Err(bad(format!("x-forge.factoryRef `{reference}` is not a plain git ref")));
    }
    let top = git(root, &["rev-parse", "--show-toplevel"], None)
        .map_err(|_| bad("x-forge.factoryRef needs the factory to be in a git checkout".into()))?;
    let prefix = git(root, &["rev-parse", "--show-prefix"], None).unwrap_or_default();
    let commit = git(
        root,
        &["rev-parse", "--verify", "--quiet", &format!("{reference}^{{commit}}")],
        None,
    )
    .map_err(|_| {
        bad(format!(
            "x-forge.factoryRef `{reference}` names no commit in the factory's repository"
        ))
    })?;
    let dir = std::env::temp_dir().join(crate::runs::new_id("forge-bench"));
    let ex = Export {
        dir: dir.clone(),
        commit: commit.clone(),
    };
    std::fs::create_dir_all(dir.join("tree")).map_err(|e| bad(format!("create a directory for the factory: {e}")))?;
    let index = dir.join("index");
    let tree = match prefix.trim_end_matches('/') {
        "" => commit.clone(),
        p => format!("{commit}:{p}"),
    };
    let top = PathBuf::from(top);
    git(&top, &["read-tree", &tree], Some(&index))
        .map_err(|e| bad(format!("the factory directory does not exist at `{reference}`: {e}")))?;
    let dest = format!("{}/", dir.join("tree").display());
    git(
        &top,
        &["checkout-index", "--all", "--force", &format!("--prefix={dest}")],
        Some(&index),
    )
    .map_err(|e| bad(format!("check out the factory at `{reference}`: {e}")))?;
    Ok(ex)
}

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
    // Validate, plan, and check out the configuration's factory revision, off the async loop.
    let prepared = tokio::task::spawn_blocking(move || -> Result<(Checked, Plan, Option<Export>), EngineError> {
        let live = validate::check(&root);
        let plan = bench::plan(&live, &suite, &request)?;
        let Some(reference) = plan.factory_ref.clone() else {
            return Ok((live, plan, None));
        };
        let ex = export(&root, &reference, &plan.suite_file)?;
        let at = validate::check(&ex.dir.join("tree"));
        if !at.report.valid {
            let errors: Vec<_> = at
                .report
                .diagnostics
                .iter()
                .filter(|d| d.severity == crate::diagnostics::Severity::Error)
                .cloned()
                .collect();
            return Err(EngineError::Unprocessable(
                format!(
                    "the factory at x-forge.factoryRef `{reference}` has {} error(s)",
                    errors.len()
                ),
                errors,
            ));
        }
        Ok((at, plan, Some(ex)))
    })
    .await;
    let (checked, plan, ex) = match prepared {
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
    let commit = ex.as_ref().map(|e| e.commit.clone());
    let result = tx(&state, move |tx, env| {
        let view = bench::create(tx, env, &factory, &checked, &plan, commit)?;
        // The snapshot is stored; the checkout is no longer needed.
        drop(ex);
        Ok(view)
    })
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
