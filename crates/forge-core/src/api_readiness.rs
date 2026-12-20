//! A static assessment has no run, lease, runner or contribution. The GitHub
//! reader pins one commit. Only findings and source locations leave the server.
use crate::api_runs::{engine_error, json_ok};
use crate::hosts::{self, Host, RepoId};
use crate::readiness::{self, Check};
use crate::readiness_host::{self, View};
use crate::runs::{self, EngineError};
use crate::server::{AppState, factory_ctx, problem};
use crate::snapshot::Snapshot;
use axum::extract::{Query, Request};
use axum::http::{StatusCode, header};
use axum::response::Response;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Scope {
    host: String,
    owner: String,
    name: String,
    worker: String,
    #[serde(default, rename = "ref")]
    reference: String,
    #[serde(default)]
    directory: String,
    budget: Option<u64>,
}

impl Scope {
    fn repository(&self) -> Result<RepoId, String> {
        let path = format!("{}/{}/{}", self.host, self.owner, self.name);
        let id = hosts::parse_path(&path)?;
        if id.owner.contains('/') || id.path() != path || path.len() > 512 {
            return Err("Use a GitHub host, owner and repository name.".into());
        }
        if self.worker.is_empty() || self.worker.len() > 256 {
            return Err("Select a factory worker.".into());
        }
        if self.reference.len() > 256 || self.reference.chars().any(char::is_control) {
            return Err("Use a branch, tag or commit of at most 256 bytes.".into());
        }
        if !self.directory.is_empty() && !runs::plain_context_directory(&self.directory) {
            return Err("The task directory must be relative to the checkout.".into());
        }
        if !matches!(self.budget, None | Some(1..=1_000_000)) {
            return Err("The token budget must be between 1 and 1,000,000.".into());
        }
        Ok(id)
    }
}

struct Setup {
    snapshot: Snapshot,
    host: Host,
    harness: String,
    argv: Vec<String>,
    repositories: usize,
}

fn setup(state: &AppState, factory: &str, snapshot: Snapshot, id: &RepoId, worker: &str) -> Result<Setup, EngineError> {
    let selected = runs::resolve_in(&snapshot, None, worker).map_err(EngineError::BadRequest)?;
    let mut required = selected.required_repos.clone();
    if let Some(plan) = snapshot.plan() {
        let workers = plan
            .scopes
            .iter()
            .map(|s| &s.worker)
            .chain(plan.stages.iter().map(|s| &s.worker));
        for name in workers.collect::<std::collections::BTreeSet<_>>() {
            let resolved = runs::resolve_in(&snapshot, None, name).map_err(EngineError::BadRequest)?;
            required.extend(resolved.required_repos);
        }
    }
    // Reuse the run policy and checkout selection without advancing the
    // scheduler or checking the open-PR quota. This request cannot open a PR.
    let mut config = snapshot.factory.clone();
    if let Some(policy) = config
        .pointer_mut("/x-forge/repositoryPolicy")
        .and_then(|p| p.as_object_mut())
    {
        policy.remove("maxOpenContributions");
    }
    let target = hosts::Target {
        host: Some(id.host.clone()),
        owner: Some(id.owner.clone()),
        name: Some(id.name.clone()),
        ..Default::default()
    };
    let mut db = state.db();
    let tx = db.conn().transaction()?;
    let repositories = runs::repositories(&tx, factory, &config, &required, &[target])
        .map_err(|d| EngineError::Unprocessable("Repository unavailable under this factory's policy.".into(), d))?;
    let host =
        hosts::find(&tx, Some(&config), &id.host)?.ok_or_else(|| EngineError::NotFound("Unknown code host".into()))?;
    if host.kind() != "github" {
        return Err(EngineError::Unprocessable(
            "Agent Readiness currently supports GitHub hosts.".into(),
            vec![],
        ));
    }
    let key = selected.executor();
    let argv = runs::load_executors(&tx, factory)?.remove(key).unwrap_or_default();
    let program = argv.first().and_then(|p| p.rsplit(['/', '\\']).next()).unwrap_or("");
    let harness = match (key, program) {
        ("default", "claude" | "claude.exe") => "claude-code",
        ("default", "codex" | "codex.exe") => "codex",
        _ => key,
    }
    .to_string();
    Ok(Setup {
        snapshot,
        host,
        harness,
        argv,
        repositories: repositories.len(),
    })
}

fn launch_check(setup: &Setup, scope: &Scope, view: &View) -> Check {
    let context = &setup.snapshot.factory["x-forge"]["context"];
    let directory = context["directory"].as_str().unwrap_or_default();
    let mut check = Check {
        id: "launch-directory".into(),
        title: "Worker launch directory".into(),
        status: "pass".into(),
        required: true,
        evidence: vec![],
        fix: String::new(),
        sources: vec![],
    };
    let program = setup
        .argv
        .first()
        .and_then(|p| p.rsplit(['/', '\\']).next())
        .unwrap_or("");
    if program.is_empty() {
        check.status = "fail".into();
        check.evidence.push("No executor is configured for this worker.".into());
        check.fix = "Assign the worker an executor in Settings.".into();
    } else if setup.repositories != 1 {
        check.status = "unverified".into();
        check.evidence.push(format!(
            "The factory prepares {} repositories and launches in the shared workspace.",
            setup.repositories
        ));
        check.fix = "Scope this worker to a single checkout or verify multi-repository discovery separately.".into();
    } else if context["repositoryRoot"] != true || directory != scope.directory {
        check.status = "fail".into();
        check.evidence.push(if context["repositoryRoot"] == true {
            format!(
                "Configured checkout directory '{}' differs from the selection.",
                if directory.is_empty() { "." } else { directory }
            )
        } else {
            "The executor starts in the workspace above the checkout.".into()
        });
        check.fix = if scope.directory.is_empty() {
            "Set x-forge.context.repositoryRoot to true and omit x-forge.context.directory in factory.yaml.".into()
        } else {
            format!(
                "Enable x-forge.context.repositoryRoot and set x-forge.context.directory to {}.",
                scope.directory
            )
        };
    } else if !directory.is_empty() && !view.paths.keys().any(|p| p.starts_with(&format!("{directory}/"))) {
        check.status = if view.gaps.is_empty() { "fail" } else { "unverified" }.into();
        check
            .evidence
            .push("No tracked files were found under the selected directory.".into());
        check.fix = "Select a directory present at this revision.".into();
    } else if !matches!(
        (setup.harness.as_str(), program),
        ("codex", "codex" | "codex.exe") | ("claude-code", "claude" | "claude.exe")
    ) || setup.argv.iter().any(|a| {
        matches!(
            a.split('=').next().unwrap_or(""),
            "-C" | "--cd" | "--cwd" | "--bare" | "--setting-sources" | "--safe-mode"
        )
    }) {
        check.status = "unverified".into();
        check
            .evidence
            .push("The executor uses a custom command or overrides normal discovery.".into());
        check.fix = "Verify the launch directory and instruction discovery with this executor.".into();
    } else {
        check.evidence.push(format!(
            "Configured to start inside the checkout at {}.",
            if directory.is_empty() { "." } else { directory }
        ));
    }
    check
}

fn summarize(scope: &Scope, setup: &Setup, view: &View) -> Response {
    let budget = scope.budget.unwrap_or(4096);
    let mut checks = readiness::assess(readiness::Input {
        harness: &setup.harness,
        directory: &scope.directory,
        paths: &view.paths,
        files: &view.files,
        snapshot: &setup.snapshot,
        worker: &scope.worker,
        budget,
        complete: view.gaps.is_empty(),
    });
    checks.insert(0, launch_check(setup, scope, view));
    let complete = view.gaps.is_empty();
    checks.push(Check {
        id: "scan-coverage".into(),
        title: "Assessment coverage".into(),
        status: if complete { "pass" } else { "unverified" }.into(),
        required: true,
        evidence: if complete {
            vec![format!(
                "Read the full tree and {} scoped guidance files.",
                view.files.len()
            )]
        } else {
            view.gaps.clone()
        },
        fix: "Verify access, narrow the task directory or split oversized guidance and check again.".into(),
        sources: vec![],
    });
    let tokens: u64 = checks
        .iter()
        .flat_map(|c| &c.sources)
        .filter(|s| s.mode == "startup")
        .map(|s| s.tokens)
        .fold(0u64, u64::saturating_add);
    let status = if checks.iter().any(|c| c.required && c.status == "fail") {
        "fail"
    } else if !checks.iter().any(|c| c.required) || checks.iter().any(|c| c.required && c.status != "pass") {
        "unverified"
    } else {
        "pass"
    };
    let fingerprint = Snapshot::hash(
        &json!([
            "readiness-v1",
            scope.host,
            scope.owner,
            scope.name,
            view.revision,
            scope.directory,
            scope.worker,
            setup.harness,
            setup.argv,
            budget,
            Snapshot::hash(&setup.snapshot.to_json())
        ])
        .to_string(),
    );
    let mut response = json_ok(json!({
        "revision":view.revision, "worker":scope.worker, "harness":setup.harness,
        "directory":scope.directory, "fingerprint":fingerprint, "budget":budget,
        "tokens":tokens, "status":status, "checks":checks
    }));
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-store"));
    response
}

pub async fn report(state: Arc<AppState>, req: Request) -> Response {
    let ctx = factory_ctx(&req);
    let Ok(Query(scope)) = Query::<Scope>::try_from_uri(req.uri()) else {
        return problem(
            StatusCode::BAD_REQUEST,
            "Select a host, owner, repository and worker.",
            json!({}),
        );
    };
    let id = match scope.repository() {
        Ok(id) => id,
        Err(e) => return problem(StatusCode::BAD_REQUEST, e, json!({})),
    };
    let checked = match crate::server::checked(ctx.root).await {
        Ok(c) => c,
        Err(r) => return r,
    };
    if !checked.report.valid {
        return problem(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Correct the factory errors before scanning.",
            json!({"diagnostics":checked.report.diagnostics}),
        );
    }
    let st = state.clone();
    let target = id.clone();
    let worker = scope.worker.clone();
    let setup = match tokio::task::spawn_blocking(move || {
        let snapshot = Snapshot::take(&checked).map_err(EngineError::BadRequest)?;
        setup(&st, &ctx.id, snapshot, &target, &worker)
    })
    .await
    {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => return engine_error(e),
        Err(_) => {
            return problem(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Could not read the factory.",
                json!({}),
            );
        }
    };
    let host = &setup.host;
    let login = (state.local_login()
        && host.host == "github.com"
        && host.api_url() == "https://api.github.com"
        && host.spec.auth.github_app.is_none()
        && host.spec.auth.token.is_none())
    .then(|| state.secret("GITHUB_TOKEN").or_else(|| state.secret("GH_TOKEN")))
    .flatten();
    let secrets = |n: &str| state.secret(n);
    let api = crate::codehost::Api {
        http: crate::contrib::http(),
        host,
        secrets: &secrets,
    };
    let scan = readiness_host::inspect(&api, &id, &scope.reference, &setup.harness, &scope.directory, login);
    match tokio::time::timeout(std::time::Duration::from_secs(60), scan).await {
        Ok(Ok(view)) => summarize(&scope, &setup, &view),
        Ok(Err(e)) => problem(StatusCode::UNPROCESSABLE_ENTITY, e, json!({})),
        Err(_) => problem(
            StatusCode::UNPROCESSABLE_ENTITY,
            "GitHub assessment timed out. Retry the scan.",
            json!({}),
        ),
    }
}
