//! The run engine: walks a blueprint from an intent and records every step in SQLite.
//!
//! Every function here runs inside one SQLite transaction that the caller commits, so a run never
//! moves half way. The server holds the only connection.
//!
//! A run moves like this. Entering a scope follows its `start` edge, or, when `start` lists
//! conditional edges, queues a routing session on the scope's worker to pick one. Entering a leaf
//! stage queues a stage session: `inline` when the stage's worker drives the scope, `child`
//! otherwise. Entering a nested stage enters its scope. When a stage's result is stored, gates
//! without `when` open. While a gate is open the run is `gated` and no edge is followed. When no
//! gate is open, an inline stage follows the `next` it returned; a child stage gets a routing
//! session on the scope's worker, which may open gates with `when` (on the first routing of the
//! visit) and picks `next`. `next` must be an outgoing edge of the stage; `end` counts only through a declared
//! edge to it. Reaching `end`
//! completes the scope; completing the root scope completes the run.

use crate::blueprint::{Blueprint, Edge, Stage};
use crate::diagnostics::{Diagnostic, Severity};
use crate::hosts;
use crate::packet;
use crate::resolve::{self, Resolved};
use crate::snapshot::Snapshot;
use crate::validate::{self, Checked};
use base64::Engine;
use rand::Rng;
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};

/// The runner endpoint that `forge agent` uses. It also serves sessions with no runner.
pub const HOST_RUNNER: &str = "host";
pub const DEFAULT_MAX_STAGE_VISITS: i64 = 25;
pub const DEFAULT_MAX_ATTEMPTS_PER_VISIT: i64 = 3;
pub const DEFAULT_MAX_WALL_CLOCK_MINUTES: i64 = 240;

/// What the engine needs from the server for one call.
pub struct Env<'a> {
    /// Unix milliseconds.
    pub now: i64,
    pub lease_ms: i64,
    /// Reads a secret value from the server's environment.
    pub secret: &'a (dyn Fn(&str) -> Option<String> + Send + Sync),
    /// The server runs its own runners (`forge serve` on a loopback address): a `claude-code`
    /// session on the `host` runner whose auth secret is unset runs with the Claude login of the
    /// user who started the server.
    pub local_login: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Conflict(String),
    #[error("{0}")]
    Forbidden(String),
    #[error("{0}")]
    Unprocessable(String, Vec<Diagnostic>),
    #[error("{0}")]
    BadRequest(String),
    #[error("database: {0}")]
    Db(#[from] rusqlite::Error),
}

pub(crate) type R<T> = Result<T, EngineError>;

// ---- requests and results ------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateRun {
    pub intent: String,
    /// Repositories to prepare besides the factory's: a listed one by owner and name, any
    /// other by `{host, owner, name}` or `url` (phase 10).
    #[serde(default)]
    pub repositories: Vec<hosts::Target>,
    /// `automations/<name>/automation.md` to start the run from.
    #[serde(default)]
    pub automation: Option<String>,
    /// For the scheduler: the schedule trigger that fired.
    #[serde(default)]
    pub schedule: Option<String>,
}

/// Where a run came from, when an automation started it. Stored with the run, so a later edit
/// to the automation does not change a run in progress.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Origin {
    pub automation: String,
    /// `schedule`, `provider`, `webhook` or `manual`.
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub webhook: Option<String>,
    /// The `webhook_deliveries` row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery: Option<String>,
    /// The automation's prompt, the Markdown body of `automation.md`.
    #[serde(default)]
    pub prompt: String,
    /// The automation's frontmatter, for its target and per-run overrides.
    #[serde(default)]
    pub front: Value,
    /// What the delivery said, for `materials.delivery`. Untrusted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub materials: Option<Value>,
    /// Set by `create_run`: the worker an automation targets (none for a stage target).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker: Option<String>,
    /// Set by `create_run`: for a delivery, the target worker's secrets. No session gets others.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_cap: Option<Vec<String>>,
    /// For a benchmark trial (kind `benchmark`): the trial, its configuration's overrides and
    /// the commits it pins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub benchmark: Option<Trial>,
}

/// What a benchmark trial adds to its run (phase 7).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Trial {
    /// The `benchmark_trials` row.
    pub id: String,
    /// The suite's directory slug.
    pub suite: String,
    pub task: String,
    pub configuration: String,
    /// `model` or `harness` overrides by worker, from the configuration.
    #[serde(default)]
    pub overrides: BTreeMap<String, Value>,
    /// The task's `startingRepoRefs`, each as `{ codeForge, owner, name, ref }`.
    #[serde(default)]
    pub refs: Vec<Value>,
}

impl Origin {
    fn grounding(&self) -> bool {
        self.benchmark.is_some() && self.front["grounding"] == true
    }

    /// Whether an outside payload started the run.
    pub fn external(&self) -> bool {
        matches!(self.kind.as_str(), "provider" | "webhook")
    }

    pub fn stage(&self) -> Option<&str> {
        self.front.get("stage").and_then(Value::as_str)
    }

    /// `x-forge.untrustedIntake: true` forces `networkPolicy: {}` for the first stage.
    pub fn untrusted_intake(&self) -> bool {
        self.front
            .pointer("/x-forge/untrustedIntake")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    /// `x-forge.runSecrets`: the secrets a delivery's run may hold, in place of the target
    /// worker's list.
    pub fn run_secrets(&self) -> Option<Vec<String>> {
        run_secrets(&self.front)
    }

    /// The `trigger` field of the `Run` view.
    pub fn view(&self) -> Value {
        if let Some(t) = &self.benchmark {
            return json!({
                "id": t.id,
                "suite": t.suite,
                "task": t.task,
                "configuration": t.configuration,
            });
        }
        let mut m = Map::new();
        m.insert("automation".into(), json!(self.automation));
        m.insert("kind".into(), json!(self.kind));
        put(&mut m, "provider", self.provider.clone());
        put(&mut m, "event", self.event.clone());
        put(&mut m, "schedule", self.schedule.clone());
        put(&mut m, "webhook", self.webhook.clone());
        put(&mut m, "delivery", self.delivery.clone());
        if let Some(st) = self.stage() {
            m.insert("stage".into(), json!(st));
        }
        put(&mut m, "worker", self.worker.clone());
        Value::Object(m)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Artifact {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
}

/// The contents of `result.json`. Unknown keys are ignored, because agents add them.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionResult {
    #[serde(default)]
    pub outputs: Option<String>,
    #[serde(default)]
    pub artifacts: Vec<Artifact>,
    #[serde(default)]
    pub open_gates: Vec<String>,
    #[serde(default)]
    pub next: Option<String>,
    /// A URL the agent opened (phase 2), or `{title, body}` for the pull request Forge opens
    /// when the stage declares `x-forge.openPullRequest` (phase 10).
    #[serde(default)]
    pub pull_request: Option<Value>,
}

impl SessionResult {
    /// The pull request URL the agent reported, when it reported one.
    pub fn pull_request_url(&self) -> Option<&str> {
        let u = match self.pull_request.as_ref()? {
            Value::String(s) => s.as_str(),
            v => v.get("url")?.as_str()?,
        };
        (u.starts_with("https://") || u.starts_with("http://")).then_some(u)
    }
}

/// A branch the runner pushed for a session (phase 10).
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Pushed {
    pub host: String,
    pub owner: String,
    pub name: String,
    pub branch: String,
    pub head_commit: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SubmitResult {
    pub lease_id: String,
    pub exit_code: i32,
    #[serde(default)]
    pub timed_out: bool,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub result: Option<Value>,
    /// The changes the session committed in its repositories, as `git diff` text. Kept up to
    /// [`DIFF_CAP`] bytes.
    #[serde(default)]
    pub diff: Option<String>,
    /// Branches the runner pushed after the agent exited (phase 10).
    #[serde(default)]
    pub pushed: Vec<Pushed>,
}

/// The most of a visit's repository diff that is kept, and that a judge reads.
pub const DIFF_CAP: usize = 64 * 1024;

/// `text` cut to at most `cap` bytes on a character boundary, with a note when it was cut.
pub fn capped(text: &str, cap: usize) -> String {
    if text.len() <= cap {
        return text.to_string();
    }
    let mut end = cap;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n[the diff was cut at {} KiB]\n", &text[..end], cap / 1024)
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Accepted {
    pub session_id: String,
    /// `accepted`, `retry` or `failed`.
    pub outcome: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub run_status: String,
}

// ---- small helpers -------------------------------------------------------------------------

pub fn new_id(prefix: &str) -> String {
    let mut b = [0u8; 10];
    rand::rng().fill_bytes(&mut b);
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{prefix}_{hex}")
}

fn new_lease() -> String {
    let mut b = [0u8; 24];
    rand::rng().fill_bytes(&mut b);
    format!("lease_{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b))
}

pub fn time(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .unwrap_or_default()
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn edge_json(e: &Edge) -> Value {
    let mut m = Map::new();
    m.insert("stage".into(), Value::String(e.target.clone()));
    if let Some(w) = &e.when {
        m.insert("when".into(), Value::String(w.clone()));
    }
    Value::Object(m)
}

/// Replaces every non-empty secret value with `[secret:NAME]`, longest value first.
pub struct Redactor {
    pairs: Vec<(String, String)>,
}

impl Redactor {
    pub fn new(names: &[String], secret: &(dyn Fn(&str) -> Option<String> + Send + Sync)) -> Redactor {
        let mut pairs: Vec<(String, String)> = names
            .iter()
            .filter_map(|n| secret(n).filter(|v| !v.is_empty()).map(|v| (v, n.clone())))
            .collect();
        pairs.sort_by_key(|p| std::cmp::Reverse(p.0.len()));
        Redactor { pairs }
    }

    pub fn text(&self, s: &str) -> String {
        let mut out = s.to_string();
        for (value, name) in &self.pairs {
            if out.contains(value.as_str()) {
                out = out.replace(value.as_str(), &format!("[secret:{name}]"));
            }
        }
        out
    }

    pub fn value(&self, v: &mut Value) {
        match v {
            Value::String(s) => *s = self.text(s),
            Value::Array(a) => a.iter_mut().for_each(|x| self.value(x)),
            Value::Object(o) => o.values_mut().for_each(|x| self.value(x)),
            _ => {}
        }
    }
}

// ---- loading -------------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct RunRow {
    id: String,
    factory: String,
    intent: String,
    status: String,
    repositories: Value,
    stage_visits: i64,
    max_stage_visits: i64,
    max_attempts: i64,
    origin: Option<Origin>,
}

struct Ctx {
    run: RunRow,
    snap: Snapshot,
    bp: Blueprint,
    executors: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone)]
pub(crate) struct VisitRow {
    pub(crate) id: i64,
    seq: i64,
    scope: usize,
    stage: String,
    worker: String,
    mode: String,
    #[allow(dead_code)]
    status: String,
    outputs: Option<String>,
    artifacts: Value,
    routings: i64,
    attempts: i64,
}

const VISIT_COLS: &str = "id, seq, scope, stage, worker, mode, status, outputs, artifacts, routings, attempts";

fn visit_row(r: &rusqlite::Row) -> rusqlite::Result<VisitRow> {
    let artifacts: String = r.get(8)?;
    Ok(VisitRow {
        id: r.get(0)?,
        seq: r.get(1)?,
        scope: r.get::<_, i64>(2)? as usize,
        stage: r.get(3)?,
        worker: r.get(4)?,
        mode: r.get(5)?,
        status: r.get(6)?,
        outputs: r.get(7)?,
        artifacts: serde_json::from_str(&artifacts).unwrap_or(json!([])),
        routings: r.get(9)?,
        attempts: r.get(10)?,
    })
}

fn load_visit(tx: &Transaction, id: i64) -> R<VisitRow> {
    Ok(tx.query_row(
        &format!("SELECT {VISIT_COLS} FROM stage_visits WHERE id = ?1"),
        [id],
        visit_row,
    )?)
}

/// The executors a factory's sessions use: the forge-wide defaults, with the factory's own
/// rows in their place.
pub(crate) fn load_executors(tx: &Transaction, factory: &str) -> R<BTreeMap<String, Vec<String>>> {
    let mut st = tx.prepare(
        "SELECT harness, argv FROM executors WHERE factory_id IS NULL OR factory_id = ?1
         ORDER BY factory_id IS NOT NULL",
    )?;
    let rows = st
        .query_map([factory], |r| {
            let argv: String = r.get(1)?;
            Ok((r.get::<_, String>(0)?, serde_json::from_str(&argv).unwrap_or_default()))
        })?
        .collect::<Result<Vec<(String, Vec<String>)>, _>>()?;
    Ok(rows.into_iter().collect())
}

/// The snapshot a run started with.
/// Whether run `run`'s snapshot holds its scorers, so scoring never reads the live tree.
pub(crate) fn scorers_kept(tx: &Transaction, run: &str) -> R<bool> {
    Ok(tx.query_row("SELECT scorers_kept FROM runs WHERE id = ?1", [run], |r| r.get(0))?)
}

pub(crate) fn snapshot_of(tx: &Transaction, run_id: &str) -> R<Snapshot> {
    Ok(load_ctx(tx, run_id)?.snap)
}

fn load_ctx(tx: &Transaction, run_id: &str) -> R<Ctx> {
    let (run, tree): (RunRow, String) = tx
        .query_row(
            "SELECT r.id, r.intent, r.status, r.repositories, r.stage_visits, r.max_stage_visits,
                    r.max_attempts_per_visit, s.tree, ifnull(r.factory_id, ''), r.origin
             FROM runs r JOIN factory_snapshots s ON s.id = r.snapshot_id WHERE r.id = ?1",
            [run_id],
            |r| {
                let repos: String = r.get(3)?;
                let origin: Option<String> = r.get(9)?;
                Ok((
                    RunRow {
                        id: r.get(0)?,
                        factory: r.get(8)?,
                        intent: r.get(1)?,
                        status: r.get(2)?,
                        repositories: serde_json::from_str(&repos).unwrap_or(json!([])),
                        stage_visits: r.get(4)?,
                        max_stage_visits: r.get(5)?,
                        max_attempts: r.get(6)?,
                        origin: origin.and_then(|o| serde_json::from_str(&o).ok()),
                    },
                    r.get(7)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| EngineError::NotFound(format!("no run {run_id}")))?;
    let snap: Snapshot = serde_json::from_str(&tree)
        .map_err(|e| EngineError::Conflict(format!("the run's snapshot does not load: {e}")))?;
    let bp = snap
        .plan()
        .ok_or_else(|| EngineError::Conflict("the run's snapshot has no blueprint and no foreman".into()))?;
    let executors = load_executors(tx, &run.factory)?;
    Ok(Ctx {
        run,
        snap,
        bp,
        executors,
    })
}

impl Ctx {
    fn stage(&self, name: &str) -> R<&Stage> {
        self.bp
            .stage(name)
            .ok_or_else(|| EngineError::Conflict(format!("stage `{name}` is not in the run's blueprint")))
    }

    fn stage_node(&self, stage: &Stage) -> Value {
        self.snap
            .factory
            .pointer(&stage.pointer)
            .cloned()
            .unwrap_or(Value::Null)
    }

    fn resolve(&self, worker: &str) -> Result<Resolved, String> {
        resolve_in(&self.snap, self.run.origin.as_ref(), worker)
    }

    /// The edges a visit's decision chooses among.
    fn edges(&self, visit: &VisitRow) -> R<Vec<Edge>> {
        if visit.mode == "solo" {
            return Ok(Vec::new());
        }
        if visit.mode == "start" {
            return Ok(self.bp.scopes[visit.scope].start.clone());
        }
        Ok(self.stage(&visit.stage)?.to.clone())
    }
}

/// Resolves `worker` for a run: its inheritance, then, for the worker an automation targets, the
/// automation's overrides, then the cap on secrets a delivery's run may hold.
pub(crate) fn resolve_in(snap: &Snapshot, origin: Option<&Origin>, worker: &str) -> Result<Resolved, String> {
    let front = snap
        .workers
        .get(worker)
        .map(|w| w.front.clone())
        .ok_or_else(|| format!("worker `{worker}` is not in the run's snapshot"))?;
    let mut r = resolve::resolve(&snap.factory, worker, &front)?;
    if let Some(o) = origin {
        if o.worker.as_deref() == Some(worker) && o.benchmark.is_none() {
            r = resolve::apply_automation(&snap.factory, r, &o.front)?;
        }
        // A benchmark configuration overrides `model` or `harness` for the workers it names.
        if let Some(ov) = o.benchmark.as_ref().and_then(|t| t.overrides.get(worker)) {
            r = resolve::apply_automation(&snap.factory, r, ov)?;
        }
        if let Some(cap) = &o.secret_cap {
            r.secrets.retain(|s| cap.contains(s));
        }
    }
    Ok(r)
}

/// Reads `x-forge.runSecrets` from an automation's front matter.
pub fn run_secrets(front: &Value) -> Option<Vec<String>> {
    front
        .pointer("/x-forge/runSecrets")
        .and_then(Value::as_array)
        .map(|l| l.iter().filter_map(Value::as_str).map(str::to_string).collect())
}

// ---- create --------------------------------------------------------------------------------

pub(crate) fn diagnostic(rule: &str, file: &str, pointer: &str, message: String) -> Diagnostic {
    Diagnostic {
        severity: Severity::Error,
        rule: rule.to_string(),
        file: file.to_string(),
        pointer: pointer.to_string(),
        message,
        line: None,
        column: None,
    }
}

fn budget(factory: &Value) -> Result<(i64, i64, i64), Vec<Diagnostic>> {
    let b = factory.pointer("/x-forge/budget");
    let mut bad = Vec::new();
    let mut get = |key: &str, default: i64| -> i64 {
        match b.and_then(|b| b.get(key)) {
            None | Some(Value::Null) => default,
            Some(v) => match v.as_i64().filter(|n| *n > 0) {
                Some(n) => n,
                None => {
                    bad.push(diagnostic(
                        "x-forge-budget",
                        "factory.yaml",
                        &format!("/x-forge/budget/{key}"),
                        format!("x-forge.budget.{key} must be a positive integer"),
                    ));
                    default
                }
            },
        }
    };
    let out = (
        get("maxStageVisits", DEFAULT_MAX_STAGE_VISITS),
        get("maxAttemptsPerVisit", DEFAULT_MAX_ATTEMPTS_PER_VISIT),
        get("maxWallClockMinutes", DEFAULT_MAX_WALL_CLOCK_MINUTES),
    );
    if bad.is_empty() { Ok(out) } else { Err(bad) }
}

/// The repositories a run prepares: those not `deferred`, each worker's `requiredRepos`, and the
/// ones the request names. A named repository the factory lists is prepared as listed; any other
/// passes `x-forge.repositoryPolicy` (phase 10). Unique by host, owner and name. Each entry
/// records its host, clone URL, write mode (`direct`, `fork` or `auto`) and why it was allowed.
pub(crate) fn repositories(
    tx: &Transaction,
    factory_id: &str,
    factory: &Value,
    required: &[Value],
    requested: &[hosts::Target],
) -> Result<Vec<Value>, Vec<Diagnostic>> {
    let default_forge = factory
        .get("codeForges")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(Value::as_str)
        .unwrap_or("github")
        .to_string();
    let listed: Vec<(String, String, String, bool)> = factory
        .get("repositories")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|r| {
            Some((
                r.get("codeForge")
                    .and_then(Value::as_str)
                    .unwrap_or(&default_forge)
                    .to_string(),
                r.get("owner")?.as_str()?.to_string(),
                r.get("name")?.as_str()?.to_string(),
                r.get("deferred").and_then(Value::as_bool).unwrap_or(false),
            ))
        })
        .collect();
    let known = hosts::all(tx, Some(factory)).unwrap_or_default();
    let policy = hosts::Policy::of(factory);
    // (codeForge, host, owner, name, why, base)
    type Entry = (String, String, String, String, String, Option<String>);
    let mut out: Vec<Entry> = Vec::new();
    let mut add = |k: Entry| {
        if !out.iter().any(|e| e.1 == k.1 && e.2 == k.2 && e.3 == k.3) {
            out.push(k);
        } else if k.5.is_some()
            && let Some(e) = out.iter_mut().find(|e| e.1 == k.1 && e.2 == k.2 && e.3 == k.3)
        {
            e.5 = k.5;
        }
    };
    let listed_entry = |f: &str, o: &str, n: &str| -> Entry {
        (
            f.into(),
            hosts::host_for_forge(f),
            o.into(),
            n.into(),
            "listed".into(),
            None,
        )
    };
    for (f, o, n, deferred) in &listed {
        if !deferred {
            add(listed_entry(f, o, n));
        }
    }
    let mut bad = Vec::new();
    let find = |owner: &str, name: &str, forge: Option<&str>, what: &str| -> Result<Entry, Box<Diagnostic>> {
        let hits: Vec<_> = listed
            .iter()
            .filter(|(f, o, n, _)| o == owner && n == name && forge.is_none_or(|x| x == f))
            .collect();
        match hits.as_slice() {
            [one] => Ok(listed_entry(&one.0, &one.1, &one.2)),
            [] => Err(Box::new(diagnostic(
                "run-repository",
                "factory.yaml",
                "/repositories",
                format!(
                    "{what} {owner}/{name} is not in factory.yaml repositories; name it by URL or host to target a repository the factory does not list"
                ),
            ))),
            _ => Err(Box::new(diagnostic(
                "run-repository",
                "factory.yaml",
                "/repositories",
                format!("{what} {owner}/{name} is on more than one forge; name its codeForge"),
            ))),
        }
    };
    let mut wanted = Vec::new();
    for r in required {
        let (Some(o), Some(n)) = (
            r.get("owner").and_then(Value::as_str),
            r.get("name").and_then(Value::as_str),
        ) else {
            continue;
        };
        match find(o, n, r.get("codeForge").and_then(Value::as_str), "required repository") {
            Ok(k) => wanted.push(k),
            Err(d) => bad.push(*d),
        }
    }
    let mut by_id = Vec::new();
    for r in requested {
        let base = r.base.clone().filter(|b| !b.trim().is_empty());
        if let Some(b) = &base
            && !hosts::branch_prefix_ok(b)
        {
            bad.push(diagnostic(
                "run-repository",
                "",
                "/repositories",
                format!("base `{b}` is not a plain branch name"),
            ));
            continue;
        }
        let id = if let Some(u) = &r.url {
            match hosts::parse_url(u) {
                Ok(id) => id,
                Err(e) => {
                    bad.push(diagnostic("run-repository", "", "/repositories", e));
                    continue;
                }
            }
        } else if let Some(h) = &r.host {
            match (&r.owner, &r.name) {
                (Some(o), Some(n)) => match hosts::parse_path(&format!("{h}/{o}/{n}")) {
                    Ok(id) => id,
                    Err(e) => {
                        bad.push(diagnostic("run-repository", "", "/repositories", e));
                        continue;
                    }
                },
                _ => {
                    bad.push(diagnostic(
                        "run-repository",
                        "",
                        "/repositories",
                        "a repository named by host needs owner and name".into(),
                    ));
                    continue;
                }
            }
        } else {
            match (&r.owner, &r.name) {
                (Some(o), Some(n)) => match find(o, n, r.code_forge.as_deref(), "requested repository") {
                    Ok(mut k) => {
                        k.5 = base;
                        wanted.push(k);
                    }
                    Err(d) => bad.push(*d),
                },
                _ => bad.push(diagnostic(
                    "run-repository",
                    "",
                    "/repositories",
                    "a repository needs owner and name, host, owner and name, or url".into(),
                )),
            }
            continue;
        };
        by_id.push((id, base));
    }
    for (id, base) in by_id {
        // A listed repository named by URL is the listed one.
        if let Some((f, o, n, _)) = listed
            .iter()
            .find(|(f, o, n, _)| hosts::host_for_forge(f) == id.host && *o == id.owner && *n == id.name)
        {
            let mut k = listed_entry(f, o, n);
            k.5 = base;
            wanted.push(k);
            continue;
        }
        let Some(host) = known.iter().find(|h| h.host == id.host) else {
            bad.push(diagnostic(
                "run-repository",
                "",
                "/repositories",
                format!(
                    "{} is on `{}`, which is not a known code host; add it with putCodeHost or x-forge.forgeHosts",
                    id.path(),
                    id.host
                ),
            ));
            continue;
        };
        match policy.decide(&id) {
            Ok(why) => {
                let forge = if hosts::host_for_forge(host.kind()) == id.host {
                    host.kind().to_string()
                } else {
                    id.host.clone()
                };
                wanted.push((forge, id.host.clone(), id.owner.clone(), id.name.clone(), why, base));
            }
            Err(why) => bad.push(diagnostic(
                "run-repository",
                "factory.yaml",
                "/x-forge/repositoryPolicy",
                why,
            )),
        }
    }
    for k in wanted {
        add(k);
    }
    // maxOpenContributions: open pull requests of this factory against one target.
    if let Some(max) = policy.max_open {
        for (_, h, o, n, _, _) in &out {
            let open: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM contributions WHERE factory_id = ?1 AND host = ?2 AND owner = ?3 AND name = ?4
                     AND state IN ('open', 'changes_requested')",
                    params![factory_id, h, o, n],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            if open >= max {
                bad.push(diagnostic(
                    "run-repository",
                    "factory.yaml",
                    "/x-forge/repositoryPolicy/maxOpenContributions",
                    format!(
                        "{h}/{o}/{n} already has {open} open pull request(s) from this factory (maxOpenContributions is {max})"
                    ),
                ));
            }
        }
    }
    if !bad.is_empty() {
        return Err(bad);
    }
    Ok(out
        .into_iter()
        .map(|(f, h, o, n, why, base)| {
            let mut v = json!({
                "codeForge": f,
                "host": h,
                "owner": o,
                "name": n,
                "path": format!("repos/{o}/{n}"),
                "write": policy.write.as_str(),
                "policy": why,
            });
            if let Some(host) = known.iter().find(|x| x.host == h) {
                v["cloneUrl"] = json!(host.clone_url(&o, &n));
            }
            if let Some(b) = base {
                v["base"] = json!(b);
            }
            v
        })
        .collect())
}

/// Checks out each pinned commit: a repository the run already prepares gets its `revision`; one it
/// does not is added. A trial ignores the factory's default branch for the repositories it pins.
fn pin(repos: &mut Vec<Value>, refs: &[Value]) {
    for p in refs {
        let key = |r: &Value| (r["codeForge"].clone(), r["owner"].clone(), r["name"].clone());
        match repos.iter_mut().find(|r| key(r) == key(p)) {
            Some(r) => r["revision"] = p["ref"].clone(),
            None => {
                let (o, n) = (p["owner"].as_str().unwrap_or(""), p["name"].as_str().unwrap_or(""));
                repos.push(json!({
                    "codeForge": p["codeForge"],
                    "host": hosts::host_for_forge(p["codeForge"].as_str().unwrap_or("github")),
                    "owner": o,
                    "name": n,
                    "path": format!("repos/{o}/{n}"),
                    "revision": p["ref"],
                }));
            }
        }
    }
}

/// Validates the factory, stores the snapshot and the run, and queues the first session.
pub fn create_run(
    tx: &Transaction,
    env: &Env,
    factory: &str,
    checked: &Checked,
    req: &CreateRun,
    origin: Option<Origin>,
) -> R<String> {
    if req.intent.trim().is_empty() {
        return Err(EngineError::BadRequest("intent must not be empty".into()));
    }
    if !checked.report.valid {
        let errors: Vec<Diagnostic> = checked
            .report
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .cloned()
            .collect();
        return Err(EngineError::Unprocessable(
            format!("the factory has {} error(s); run forge validate", errors.len()),
            errors,
        ));
    }
    let snap = Snapshot::take(checked).map_err(|e| {
        EngineError::Unprocessable(
            format!("the factory could not be read: {e}"),
            vec![diagnostic("snapshot", "", "", e)],
        )
    })?;
    // Without a blueprint, the foreman drives the run alone.
    let has_blueprint = snap.blueprint().is_some();
    let bp = snap.plan().ok_or_else(|| {
        EngineError::Unprocessable(
            "factory.yaml has no blueprint and no foreman".into(),
            vec![diagnostic(
                "run-blueprint",
                "factory.yaml",
                "/blueprint",
                "a run needs a blueprint or a foreman".into(),
            )],
        )
    })?;
    let executors = load_executors(tx, factory)?;
    let mut diags = Vec::new();
    // An automation's target: a stage, or a worker (the foreman when it names none).
    let mut origin = origin;
    let mut solo: Option<String> = None;
    if let Some(o) = origin.as_mut() {
        let file = match &o.benchmark {
            Some(t) => format!("benchmarks/{}/suite.yaml", t.suite),
            None => format!("automations/{}/automation.md", o.automation),
        };
        if let Some(stage) = o.stage().map(str::to_string) {
            if bp.stage(&stage).is_none() {
                diags.push(diagnostic(
                    "automation-target",
                    &file,
                    "/stage",
                    format!("stage `{stage}` is not in the blueprint"),
                ));
            }
            o.worker = None;
        } else {
            let root = bp.scopes[0].worker.clone();
            let w = o
                .front
                .get("worker")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or(root.clone());
            if !snap.workers.contains_key(&w) {
                diags.push(diagnostic(
                    "automation-target",
                    &file,
                    "/worker",
                    format!("worker `{w}` is not in workers/"),
                ));
            } else if w != root {
                solo = Some(w.clone());
            }
            o.worker = Some(w);
        }
    }
    if !has_blueprint && solo.is_none() && origin.as_ref().and_then(|o| o.stage()).is_none() {
        solo = Some(bp.scopes[0].worker.clone());
    }
    let mut workers: Vec<&str> = bp.scopes.iter().map(|s| s.worker.as_str()).collect();
    workers.extend(bp.stages.iter().map(|s| s.worker.as_str()));
    if let Some(w) = &solo {
        // A worker target runs that worker alone.
        workers = vec![w.as_str()];
    }
    let mut seen = Vec::new();
    let mut required = Vec::new();
    for w in workers {
        if seen.contains(&w) {
            continue;
        }
        seen.push(w);
        let file = format!("workers/{w}/worker.md");
        match resolve_in(&snap, origin.as_ref(), w) {
            Ok(r) => {
                if !executors.contains_key(r.executor()) {
                    diags.push(diagnostic(
                        "executor-missing",
                        &file,
                        "",
                        format!(
                            "worker `{w}` runs on the `{}` executor, which has no executors row; set FORGE_EXECUTORS for forge serve",
                            r.executor()
                        ),
                    ));
                }
                required.extend(r.required_repos.clone());
                if origin.as_ref().is_some_and(Origin::grounding) {
                    let name = r.runner.as_deref().unwrap_or(HOST_RUNNER);
                    if let Some(why) = provider_refuses("docker", name, snap.runners.get(name)) {
                        diags.push(diagnostic("grounding-runner", &file, "/runner", why));
                    }
                }
            }
            Err(e) => diags.push(diagnostic("worker-resolve", &file, "", e)),
        }
    }
    let (max_visits, max_attempts, max_minutes) = match budget(&snap.factory) {
        Ok(b) => b,
        Err(d) => {
            diags.extend(d);
            (0, 0, 0)
        }
    };
    let repos = match repositories(tx, factory, &snap.factory, &required, &req.repositories) {
        Ok(mut r) => {
            if let Some(t) = origin.as_ref().and_then(|o| o.benchmark.as_ref()) {
                pin(&mut r, &t.refs);
                if origin.as_ref().is_some_and(Origin::grounding)
                    && r.iter()
                        .any(|repo| repo.get("revision").is_none() || repo.get("policy").is_none())
                {
                    diags.push(diagnostic(
                        "grounding-repository",
                        "factory.yaml",
                        "/repositories",
                        "Every grounding checkout must be prepared by this factory and pinned in startingRepoRefs."
                            .into(),
                    ));
                }
            }
            r
        }
        Err(d) => {
            diags.extend(d);
            Vec::new()
        }
    };
    if !diags.is_empty() {
        return Err(EngineError::Unprocessable("the run cannot start".into(), diags));
    }
    // A run a delivery started holds only the secrets its automation names in
    // `x-forge.runSecrets`, else those its target worker declares.
    if let Some(o) = origin.as_mut().filter(|o| o.external())
        && let Some(cap) = o.run_secrets()
    {
        o.secret_cap = Some(cap);
    }
    if let Some(o) = origin.as_mut().filter(|o| o.external() && o.secret_cap.is_none()) {
        let target = match o.stage() {
            Some(st) => bp.stage(st).map(|s| s.worker.clone()),
            None => o.worker.clone(),
        };
        let cap = target
            .and_then(|w| resolve_in(&snap, Some(o), &w).ok())
            .map(|r| r.secrets)
            .unwrap_or_default();
        o.secret_cap = Some(cap);
    }

    let tree = snap.to_json();
    let hash = Snapshot::hash(&tree);
    let root = checked.tree.root.to_string_lossy().to_string();
    tx.execute(
        "INSERT OR IGNORE INTO factory_snapshots (factory_id, content_hash, root, git_commit, tree, created_at)
         VALUES (?6, ?1, ?2, ?3, ?4, ?5)",
        params![
            hash,
            root,
            crate::snapshot::git_commit(&checked.tree.root),
            tree,
            env.now,
            factory
        ],
    )?;
    let snapshot_id: i64 = tx.query_row(
        "SELECT id FROM factory_snapshots WHERE factory_id = ?2 AND content_hash = ?1",
        params![hash, factory],
        |r| r.get(0),
    )?;
    let id = new_id("run");
    tx.execute(
        "INSERT INTO runs (id, snapshot_id, factory_root, intent, status, repositories, max_stage_visits,
                           max_attempts_per_visit, max_wall_clock_minutes, created_at, updated_at, factory_id, origin,
                           scorers_kept)
         VALUES (?1, ?2, ?3, ?4, 'running', ?5, ?6, ?7, ?8, ?9, ?9, ?10, ?11, 1)",
        params![
            id,
            snapshot_id,
            root,
            req.intent,
            Value::Array(repos).to_string(),
            max_visits,
            max_attempts,
            max_minutes,
            env.now,
            factory,
            origin
                .as_ref()
                .map(|o| serde_json::to_string(o).expect("origin serialises"))
        ],
    )?;
    let mut ctx = load_ctx(tx, &id)?;
    let stage = origin.as_ref().and_then(|o| o.stage()).map(str::to_string);
    match (stage, solo) {
        (Some(stage), _) => enter_at(tx, env, &mut ctx, &stage)?,
        (None, Some(worker)) => enter_solo(tx, env, &mut ctx, &worker)?,
        (None, None) => enter_scope(tx, env, &mut ctx, 0)?,
    }
    Ok(id)
}

/// What a run will run, for a benchmark trial's record: the snapshot's hash and git commit, the
/// executor argv template of each harness its workers resolve to, and each runner they name,
/// with the image its runner file gives. A run that is one `solo` visit counts that worker only.
#[allow(clippy::type_complexity)]
pub(crate) fn run_record(
    tx: &Transaction,
    run: &str,
) -> R<(
    String,
    Option<String>,
    BTreeMap<String, Vec<String>>,
    BTreeMap<String, Value>,
)> {
    let ctx = load_ctx(tx, run)?;
    let (hash, commit): (String, Option<String>) = tx.query_row(
        "SELECT s.content_hash, s.git_commit FROM runs r JOIN factory_snapshots s ON s.id = r.snapshot_id
         WHERE r.id = ?1",
        [run],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let solo: Option<String> = tx
        .query_row(
            "SELECT worker FROM stage_visits WHERE run_id = ?1 AND mode = 'solo' ORDER BY seq LIMIT 1",
            [run],
            |r| r.get(0),
        )
        .optional()?;
    let workers: Vec<String> = match solo {
        Some(w) => vec![w],
        None => {
            let mut ws: Vec<String> = ctx.bp.scopes.iter().map(|s| s.worker.clone()).collect();
            ws.extend(ctx.bp.stages.iter().map(|s| s.worker.clone()));
            ws
        }
    };
    let mut executors = BTreeMap::new();
    let mut runners = BTreeMap::new();
    for w in workers {
        let Ok(r) = ctx.resolve(&w) else { continue };
        if let Some(argv) = ctx.executors.get(r.executor()) {
            executors.insert(r.executor().to_string(), argv.clone());
        }
        let name = r.runner.clone().unwrap_or_else(|| HOST_RUNNER.to_string());
        runners.insert(name.clone(), runner_image(ctx.snap.runners.get(&name)));
    }
    Ok((hash, commit, executors, runners))
}

/// `{ "image": ... }` from a runner file's Linux Docker image, or `{}` for a runner with none.
pub(crate) fn runner_image(spec: Option<&Value>) -> Value {
    match spec
        .and_then(|s| s.pointer("/platform/linux/dockerImage"))
        .and_then(Value::as_str)
    {
        Some(i) => json!({ "image": i }),
        None => json!({}),
    }
}

// ---- moving through the blueprint ----------------------------------------------------------

pub(crate) fn touch(tx: &Transaction, run: &str, now: i64) -> R<()> {
    tx.execute("UPDATE runs SET updated_at = ?2 WHERE id = ?1", params![run, now])?;
    Ok(())
}

/// Sets the run's status. Entering `gated` starts the gate wait; leaving it adds the wait to
/// `gated_ms`, which `maxWallClockMinutes` does not count.
fn set_run_status(tx: &Transaction, run: &str, status: &str, now: i64) -> R<()> {
    tx.execute(
        "UPDATE runs SET status = ?2, updated_at = ?3,
                         gated_ms = gated_ms + CASE WHEN gated_since IS NOT NULL AND ?2 != 'gated'
                                                    THEN ?3 - gated_since ELSE 0 END,
                         gated_since = CASE WHEN ?2 = 'gated' THEN COALESCE(gated_since, ?3) ELSE NULL END
         WHERE id = ?1",
        params![run, status, now],
    )?;
    Ok(())
}

fn set_visit_status(tx: &Transaction, visit: i64, status: &str, now: i64) -> R<()> {
    let done = matches!(status, "done" | "failed" | "cancelled");
    tx.execute(
        "UPDATE stage_visits SET status = ?2, finished_at = CASE WHEN ?3 THEN ?4 ELSE finished_at END WHERE id = ?1",
        params![visit, status, done, now],
    )?;
    Ok(())
}

/// Ends the run as `done`, `failed` or `cancelled`, and revokes every lease it holds.
fn finish_run(tx: &Transaction, run: &str, status: &str, reason: Option<&str>, now: i64) -> R<()> {
    tx.execute(
        "UPDATE runs SET status = ?2, reason = ?3, updated_at = ?4, finished_at = ?4,
                         gated_ms = gated_ms + CASE WHEN gated_since IS NOT NULL THEN ?4 - gated_since ELSE 0 END,
                         gated_since = NULL
         WHERE id = ?1",
        params![run, status, reason, now],
    )?;
    // A run that is done keeps its scorer sessions: they judge work that is finished. Any other
    // end stops them too.
    let keep_scorers = status == "done";
    tx.execute(
        "UPDATE sessions SET status = 'cancelled', lease_id = NULL, lease_expires_at = NULL, finished_at = ?2
         WHERE run_id = ?1 AND status IN ('ready', 'preparing', 'running') AND (kind != 'scorer' OR NOT ?3)",
        params![run, now, keep_scorers],
    )?;
    if !keep_scorers {
        tx.execute(
            "UPDATE scorer_samples SET status = 'cancelled', error = ?2 WHERE run_id = ?1 AND status = 'queued'",
            params![run, format!("the run is {status}")],
        )?;
    }
    let visit_status = if status == "done" { "done" } else { status };
    tx.execute(
        "UPDATE stage_visits SET status = ?2, finished_at = ?3
         WHERE run_id = ?1 AND status IN ('active', 'gated', 'routing')",
        params![run, visit_status, now],
    )?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn insert_visit(
    tx: &Transaction,
    ctx: &Ctx,
    scope: usize,
    stage: &str,
    worker: &str,
    runner: Option<&str>,
    mode: &str,
    status: &str,
    now: i64,
) -> R<VisitRow> {
    let seq: i64 = tx.query_row(
        "SELECT COALESCE(MAX(seq), 0) + 1 FROM stage_visits WHERE run_id = ?1",
        [&ctx.run.id],
        |r| r.get(0),
    )?;
    tx.execute(
        "INSERT INTO stage_visits (run_id, seq, scope, scope_name, stage, worker, runner, mode, status, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            ctx.run.id,
            seq,
            scope as i64,
            ctx.bp.scope_name(scope),
            stage,
            worker,
            runner,
            mode,
            status,
            now
        ],
    )?;
    load_visit(tx, tx.last_insert_rowid())
}

fn enter_scope(tx: &Transaction, env: &Env, ctx: &mut Ctx, scope: usize) -> R<()> {
    let start = ctx.bp.scopes[scope].start.clone();
    if let [only] = start.as_slice()
        && only.when.is_none()
    {
        return enter_stage(tx, env, ctx, scope, &only.target.clone());
    }
    // Conditional entry edges: the scope's worker picks one.
    let worker = ctx.bp.scopes[scope].worker.clone();
    let runner = ctx.resolve(&worker).ok().and_then(|r| r.runner);
    let visit = insert_visit(
        tx,
        ctx,
        scope,
        "start",
        &worker,
        runner.as_deref(),
        "start",
        "routing",
        env.now,
    )?;
    queue_session(tx, env, ctx, &visit, "routing")
}

/// Starts a run at `name`, which may be nested and need not be reachable from `start`. Each
/// enclosing stage gets a `scope` visit, as if the run had entered it.
fn enter_at(tx: &Transaction, env: &Env, ctx: &mut Ctx, name: &str) -> R<()> {
    let stage = ctx.stage(name)?.clone();
    let mut owners = Vec::new();
    let mut scope = stage.scope;
    while let Some(owner) = ctx.bp.scopes[scope].owner {
        owners.push(owner);
        scope = ctx.bp.stages[owner].scope;
    }
    for owner in owners.into_iter().rev() {
        let o = ctx.bp.stages[owner].clone();
        let runner = ctx.resolve(&o.worker).ok().and_then(|r| r.runner);
        insert_visit(
            tx,
            ctx,
            o.scope,
            &o.name,
            &o.worker,
            runner.as_deref(),
            "scope",
            "active",
            env.now,
        )?;
    }
    enter_stage(tx, env, ctx, stage.scope, name)
}

/// Starts a run that is one session of `worker`, for an automation that targets a worker other
/// than the foreman. Its result ends the run.
fn enter_solo(tx: &Transaction, env: &Env, ctx: &mut Ctx, worker: &str) -> R<()> {
    ctx.run.stage_visits += 1;
    tx.execute(
        "UPDATE runs SET stage_visits = ?2, updated_at = ?3 WHERE id = ?1",
        params![ctx.run.id, ctx.run.stage_visits, env.now],
    )?;
    let runner = ctx.resolve(worker).ok().and_then(|r| r.runner);
    let visit = insert_visit(tx, ctx, 0, worker, worker, runner.as_deref(), "solo", "active", env.now)?;
    queue_session(tx, env, ctx, &visit, "stage")
}

fn enter_stage(tx: &Transaction, env: &Env, ctx: &mut Ctx, scope: usize, name: &str) -> R<()> {
    if ctx.run.stage_visits >= ctx.run.max_stage_visits {
        let reason = format!(
            "maxStageVisits ({}) reached before stage `{name}`",
            ctx.run.max_stage_visits
        );
        return finish_run(tx, &ctx.run.id, "failed", Some(&reason), env.now);
    }
    ctx.run.stage_visits += 1;
    tx.execute(
        "UPDATE runs SET stage_visits = ?2, updated_at = ?3 WHERE id = ?1",
        params![ctx.run.id, ctx.run.stage_visits, env.now],
    )?;
    let stage = ctx.stage(name)?.clone();
    if stage.scope != scope {
        return Err(EngineError::Conflict(format!(
            "stage `{name}` is not in scope `{}`",
            ctx.bp.scope_name(scope)
        )));
    }
    let runner = ctx.resolve(&stage.worker).ok().and_then(|r| r.runner);
    if let Some(inner) = stage.inner {
        insert_visit(
            tx,
            ctx,
            scope,
            name,
            &stage.worker,
            runner.as_deref(),
            "scope",
            "active",
            env.now,
        )?;
        return enter_scope(tx, env, ctx, inner);
    }
    let mode = if stage.worker == ctx.bp.scopes[scope].worker {
        "inline"
    } else {
        "child"
    };
    let visit = insert_visit(
        tx,
        ctx,
        scope,
        name,
        &stage.worker,
        runner.as_deref(),
        mode,
        "active",
        env.now,
    )?;
    queue_session(tx, env, ctx, &visit, "stage")
}

/// Whether choosing `next` after this stage needs the scope's worker.
fn needs_routing(stage: &Stage) -> bool {
    let single = matches!(stage.to.as_slice(), [only] if only.when.is_none());
    !single || stage.gates.iter().any(|g| g.when.is_some())
}

/// After a stage's result (or a nested scope's completion) is stored.
fn after_stage_work(
    tx: &Transaction,
    env: &Env,
    ctx: &mut Ctx,
    visit: &VisitRow,
    inline: Option<(&[String], Option<&str>)>,
) -> R<()> {
    let stage = ctx.stage(&visit.stage)?.clone();
    let mut to_open: Vec<String> = stage
        .gates
        .iter()
        .filter(|g| g.when.is_none())
        .map(|g| g.name.clone())
        .collect();
    if let Some((open, _)) = inline {
        to_open.extend(open.iter().cloned());
    }
    if !to_open.is_empty() {
        open_gates(tx, env, ctx, visit, &to_open)?;
        return Ok(());
    }
    match inline {
        Some((_, next)) => {
            let next = next
                .map(str::to_string)
                .or_else(|| stage.to.first().map(|e| e.target.clone()))
                .unwrap_or_else(|| "end".into());
            follow(tx, env, ctx, visit, &next)
        }
        None if needs_routing(&stage) => {
            set_visit_status(tx, visit.id, "routing", env.now)?;
            queue_session(tx, env, ctx, visit, "routing")
        }
        None => {
            let next = stage.to[0].target.clone();
            follow(tx, env, ctx, visit, &next)
        }
    }
}

fn open_gates(tx: &Transaction, env: &Env, ctx: &Ctx, visit: &VisitRow, names: &[String]) -> R<()> {
    let stage = ctx.stage(&visit.stage)?;
    for (pos, g) in stage.gates.iter().enumerate() {
        if names.contains(&g.name) {
            tx.execute(
                "INSERT OR IGNORE INTO gates (visit_id, name, position, prompt, outputs, opened_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![visit.id, g.name, pos as i64, g.prompt, g.outputs, env.now],
            )?;
        }
    }
    set_visit_status(tx, visit.id, "gated", env.now)?;
    set_run_status(tx, &ctx.run.id, "gated", env.now)
}

/// Follows `next` from a finished visit.
fn follow(tx: &Transaction, env: &Env, ctx: &mut Ctx, visit: &VisitRow, next: &str) -> R<()> {
    tx.execute(
        "UPDATE stage_visits SET next = ?2 WHERE id = ?1",
        params![visit.id, next],
    )?;
    set_visit_status(tx, visit.id, "done", env.now)?;
    if next == "end" {
        end_scope(tx, env, ctx, visit.scope)
    } else {
        enter_stage(tx, env, ctx, visit.scope, next)
    }
}

/// A scope reached `end`. The root completes the run; a nested scope completes its stage, whose
/// outputs are those of the scope's last visit.
fn end_scope(tx: &Transaction, env: &Env, ctx: &mut Ctx, scope: usize) -> R<()> {
    let Some(owner) = ctx.bp.scopes[scope].owner else {
        return finish_run(tx, &ctx.run.id, "done", None, env.now);
    };
    let owner_name = ctx.bp.stages[owner].name.clone();
    let visit: VisitRow = tx.query_row(
        &format!(
            "SELECT {VISIT_COLS} FROM stage_visits WHERE run_id = ?1 AND stage = ?2 AND mode = 'scope'
             AND status = 'active' ORDER BY seq DESC LIMIT 1"
        ),
        params![ctx.run.id, owner_name],
        visit_row,
    )?;
    let last: Option<(Option<String>, String)> = tx
        .query_row(
            "SELECT outputs, artifacts FROM stage_visits WHERE run_id = ?1 AND scope = ?2 AND seq > ?3
             AND outputs IS NOT NULL ORDER BY seq DESC LIMIT 1",
            params![ctx.run.id, scope as i64, visit.seq],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((outputs, artifacts)) = last {
        tx.execute(
            "UPDATE stage_visits SET outputs = ?2, artifacts = ?3 WHERE id = ?1",
            params![visit.id, outputs, artifacts],
        )?;
    }
    let visit = load_visit(tx, visit.id)?;
    after_stage_work(tx, env, ctx, &visit, None)
}

// ---- packets -------------------------------------------------------------------------------

pub(crate) fn earlier(tx: &Transaction, run: &str, sql_filter: &str, args: &[&dyn rusqlite::ToSql]) -> R<Vec<Value>> {
    let sql = format!(
        "SELECT seq, stage, worker, outputs, artifacts FROM stage_visits WHERE run_id = ?1 AND outputs IS NOT NULL {sql_filter} ORDER BY seq"
    );
    let mut st = tx.prepare(&sql)?;
    let mut all: Vec<&dyn rusqlite::ToSql> = vec![&run];
    all.extend_from_slice(args);
    let rows = st
        .query_map(all.as_slice(), |r| {
            let artifacts: String = r.get(4)?;
            Ok(json!({
                "visit": r.get::<_, i64>(0)?,
                "stage": r.get::<_, String>(1)?,
                "worker": r.get::<_, String>(2)?,
                "outputs": r.get::<_, String>(3)?,
                "artifacts": serde_json::from_str::<Value>(&artifacts).unwrap_or(json!([])),
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn gate_answers(tx: &Transaction, run: &str, visit: Option<i64>, before_seq: i64) -> R<Vec<Value>> {
    let mut st = tx.prepare(
        "SELECT v.seq, v.stage, g.name, g.answer FROM gates g JOIN stage_visits v ON v.id = g.visit_id
         WHERE v.run_id = ?1 AND g.answer IS NOT NULL AND (?2 IS NULL OR v.id = ?2) AND v.seq <= ?3
         ORDER BY g.answered_at, g.id",
    )?;
    let rows = st
        .query_map(params![run, visit, before_seq], |r| {
            Ok(json!({
                "visit": r.get::<_, i64>(0)?,
                "stage": r.get::<_, String>(1)?,
                "gate": r.get::<_, String>(2)?,
                "answer": r.get::<_, String>(3)?,
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Builds the packet for a new session on `visit`, and the secret names it receives.
fn build_packet(tx: &Transaction, ctx: &Ctx, visit: &VisitRow, kind: &str, session: &str) -> R<(Value, Vec<String>)> {
    let routing = kind == "routing";
    let scope_worker = ctx.bp.scopes[visit.scope].worker.clone();
    let worker = if routing {
        scope_worker.clone()
    } else {
        visit.worker.clone()
    };
    let resolved = ctx
        .resolve(&worker)
        .map_err(|e| EngineError::Unprocessable(e.clone(), vec![diagnostic("worker-resolve", "", "", e)]))?;
    let template = ctx.executors.get(resolved.executor()).ok_or_else(|| {
        let msg = format!("no executors row for `{}`", resolved.executor());
        EngineError::Unprocessable(msg.clone(), vec![diagnostic("executor-missing", "", "", msg)])
    })?;
    let context = &ctx.snap.factory["x-forge"]["context"];
    let working_directory = if context["repositoryRoot"] == true
        && let Some([repo]) = ctx.run.repositories.as_array().map(Vec::as_slice)
        && let Some(path) = repo["path"].as_str()
    {
        let directory = match context.get("directory") {
            None => path.to_owned(),
            Some(d) if d.as_str().is_some_and(plain_context_directory) => {
                format!("{path}/{}", d.as_str().unwrap())
            }
            Some(_) => {
                let msg = "x-forge.context.directory must be a plain relative checkout directory";
                return Err(EngineError::Unprocessable(
                    msg.into(),
                    vec![diagnostic(
                        "context-directory",
                        "factory.yaml",
                        "/x-forge/context/directory",
                        msg.into(),
                    )],
                ));
            }
        };
        Some(directory)
    } else {
        None
    };
    let prefix = packet::workspace_prefix(working_directory.as_deref());
    let result_path = format!("{prefix}{}", resolve::RESULT_PATH);
    let argv = if working_directory.is_some() {
        let packet_path = format!("{prefix}{}", resolve::PACKET_PATH);
        let template = template
            .iter()
            .map(|arg| {
                arg.replace("{workspace}", prefix.trim_end_matches('/'))
                    .replace("{packet}", &packet_path)
                    .replace("{result}", &result_path)
            })
            .collect::<Vec<_>>();
        resolve::argv(&template, &resolved)
    } else {
        resolve::argv(template, &resolved)
    };
    let stage = if matches!(visit.mode.as_str(), "start" | "solo") {
        None
    } else {
        Some(ctx.stage(&visit.stage)?.clone())
    };
    let node = stage.as_ref().map(|s| ctx.stage_node(s)).unwrap_or(Value::Null);
    let text = |k: &str| node.get(k).and_then(Value::as_str).map(str::to_string);

    let edges: Vec<Value> = if routing || visit.mode == "inline" {
        ctx.edges(visit)?.iter().map(edge_json).collect()
    } else {
        Vec::new()
    };
    // Gates with `when` that this session may open: an inline stage's, or on the first routing.
    let gates: Vec<Value> = match &stage {
        Some(s) if (!routing && visit.mode == "inline") || (routing && visit.routings == 0) => s
            .gates
            .iter()
            .filter(|g| g.when.is_some())
            .map(|g| json!({ "name": g.name, "when": g.when, "prompt": g.prompt, "outputs": g.outputs }))
            .collect(),
        _ => Vec::new(),
    };

    let mut instructions = Map::new();
    if let Some(directory) = working_directory {
        instructions.insert("workingDirectory".into(), Value::String(directory));
    }
    let skill_catalog = context["skillCatalog"] == true && !routing;
    if skill_catalog {
        instructions.insert("skillCatalog".into(), Value::Bool(true));
    }
    let body = ctx
        .snap
        .workers
        .get(&worker)
        .map(|w| w.body.clone())
        .unwrap_or_default();
    instructions.insert("worker".into(), Value::String(body));
    if !routing && let Some(s) = &stage {
        if let Some(p) = ctx.snap.stage_prompt(&node) {
            instructions.insert("stage".into(), Value::String(p));
        }
        let _ = s;
    }
    if let Some(o) = &ctx.run.origin
        && !o.prompt.trim().is_empty()
    {
        instructions.insert("automation".into(), Value::String(o.prompt.clone()));
    }
    if let Some(i) = text("inputs") {
        instructions.insert("inputs".into(), Value::String(i));
    }
    if let Some(o) = text("outputs") {
        instructions.insert("outputs".into(), Value::String(o));
    }
    let skills: Vec<Value> = if routing {
        Vec::new()
    } else {
        ctx.snap
            .skills_for(&worker)
            .into_iter()
            .map(|s| {
                let mut m = Map::new();
                m.insert("name".into(), Value::String(s.name.clone()));
                m.insert("scope".into(), Value::String(s.scope.clone()));
                if let Some(d) = &s.description {
                    m.insert("description".into(), Value::String(d.clone()));
                }
                m.insert("content".into(), Value::String(s.content.clone()));
                if skill_catalog && !s.references.is_empty() {
                    m.insert("references".into(), json!(s.references));
                }
                Value::Object(m)
            })
            .collect()
    };
    instructions.insert("skills".into(), Value::Array(skills));
    instructions.insert(
        "result".into(),
        Value::String(packet::result_contract_at(
            kind,
            &visit.mode,
            &edges,
            &gates,
            &result_path,
        )),
    );

    let mut materials = Map::new();
    materials.insert("intent".into(), Value::String(ctx.run.intent.clone()));
    if let Some(d) = ctx.run.origin.as_ref().and_then(|o| o.materials.clone()) {
        materials.insert("delivery".into(), d);
    }
    if routing {
        materials.insert("earlierOutputs".into(), json!([]));
        if visit.mode != "start" {
            materials.insert(
                "stageResult".into(),
                json!({
                    "visit": visit.seq,
                    "stage": visit.stage,
                    "worker": visit.worker,
                    "outputs": visit.outputs.clone().unwrap_or_default(),
                    "artifacts": visit.artifacts,
                }),
            );
        }
        materials.insert(
            "gateAnswers".into(),
            Value::Array(gate_answers(tx, &ctx.run.id, Some(visit.id), visit.seq)?),
        );
    } else {
        // The latest outputs of each stage visited before this one. Logs and transcripts stay out.
        let all = earlier(tx, &ctx.run.id, "AND seq < ?2", &[&visit.seq])?;
        let mut latest: Vec<Value> = Vec::new();
        for v in all {
            latest.retain(|x| x["stage"] != v["stage"]);
            latest.push(v);
        }
        if visit.mode == "inline" {
            let same = earlier(
                tx,
                &ctx.run.id,
                "AND seq < ?2 AND scope = ?3 AND worker = ?4 AND mode = 'inline'",
                &[&visit.seq, &(visit.scope as i64), &visit.worker],
            )?;
            latest.retain(|v| !same.iter().any(|own| v["visit"] == own["visit"]));
            materials.insert("sameWorker".into(), Value::Array(same));
        }
        materials.insert("earlierOutputs".into(), Value::Array(latest));
        materials.insert(
            "gateAnswers".into(),
            Value::Array(gate_answers(tx, &ctx.run.id, None, visit.seq)?),
        );
    }

    let mut p = Map::new();
    p.insert("kind".into(), Value::String(kind.into()));
    p.insert("run".into(), Value::String(ctx.run.id.clone()));
    p.insert("session".into(), Value::String(session.into()));
    p.insert("scope".into(), Value::String(ctx.bp.scope_name(visit.scope).into()));
    p.insert("stage".into(), Value::String(visit.stage.clone()));
    p.insert("worker".into(), Value::String(worker.clone()));
    p.insert("visit".into(), Value::from(visit.seq));
    p.insert("mode".into(), Value::String(visit.mode.clone()));
    p.insert("executor".into(), Value::String(resolved.executor().into()));
    p.insert("argv".into(), json!(argv));
    match &resolved.agent {
        resolve::Agent::Model(m) => {
            p.insert("model".into(), Value::String(m.clone()));
        }
        resolve::Agent::Harness(h) => {
            let mut hm = Map::new();
            hm.insert("type".into(), Value::String(h.kind.clone()));
            hm.insert("model".into(), Value::String(h.model.clone()));
            if let Some(r) = &h.reasoning_level {
                hm.insert("reasoningLevel".into(), Value::String(r.clone()));
            }
            if let Some(a) = &h.auth {
                hm.insert("auth".into(), a.clone());
            }
            p.insert("harness".into(), Value::Object(hm));
        }
    }
    if let Some(r) = &resolved.runner {
        p.insert("runner".into(), Value::String(r.clone()));
    }
    p.insert("secrets".into(), json!(resolved.secrets));
    p.insert("mcpServers".into(), Value::Object(resolved.mcp_servers.clone()));
    let mut network_policy = resolved.network_policy.clone();
    let mut sealed = false;
    if ctx.run.origin.as_ref().is_some_and(Origin::untrusted_intake) {
        // The first stage that does work, and any routing before or after it, gets no network.
        let first: Option<i64> = tx.query_row(
            "SELECT MIN(seq) FROM stage_visits WHERE run_id = ?1 AND mode IN ('inline', 'child', 'solo')",
            [&ctx.run.id],
            |r| r.get(0),
        )?;
        if first.is_none_or(|f| visit.seq <= f) {
            network_policy = Some(json!({}));
            sealed = true;
        }
    }
    if let Some(np) = &network_policy {
        p.insert("networkPolicy".into(), np.clone());
    }
    let hosts = resolve::model_hosts(&ctx.snap.factory, resolved.executor());
    if !hosts.is_empty() {
        p.insert("modelHosts".into(), json!(hosts));
    }
    // Phase 8: the factory's cloud identity settings, which hold project numbers, pools and role
    // ARNs and never keys. `claimSession` signs a token from them for each attempt. A session
    // that has no network gets none.
    if !sealed
        && let Some(cloud) = ctx.snap.factory.get("cloudProviders").and_then(Value::as_object)
        && !cloud.is_empty()
    {
        p.insert("cloud".into(), Value::Object(cloud.clone()));
    }
    p.insert("repositories".into(), ctx.run.repositories.clone());
    // Phase 10: how this session contributes. `claimSession` mints its git credentials from it.
    // A routing session, and a session sealed by untrusted intake, only read.
    let contribute = ctx
        .snap
        .workers
        .get(&worker)
        .map(|w| hosts::Contribute::of(&w.front))
        .unwrap_or(hosts::Contribute::None);
    if !routing && !sealed && contribute != hosts::Contribute::None {
        p.insert(
            "contribute".into(),
            json!({
                "mode": contribute.as_str(),
                "branch": hosts::branch_for(&ctx.snap.factory, &ctx.run.id),
            }),
        );
    }
    p.insert("instructions".into(), Value::Object(instructions));
    p.insert("materials".into(), Value::Object(materials));
    p.insert("edges".into(), Value::Array(edges));
    p.insert("gates".into(), Value::Array(gates));
    let mut secrets = resolved.secrets;
    if ctx.run.origin.as_ref().is_some_and(Origin::grounding) {
        crate::bench::isolate(&mut p, &mut secrets);
    }
    Ok((Value::Object(p), secrets))
}

pub(crate) fn plain_context_directory(directory: &str) -> bool {
    directory.len() <= 512
        && directory.split('/').all(|part| {
            !part.is_empty()
                && !matches!(part, "." | "..")
                && !part.eq_ignore_ascii_case(".git")
                && !part.contains(['\\', ':'])
                && !part.chars().any(char::is_control)
        })
}

fn queue_session(tx: &Transaction, env: &Env, ctx: &mut Ctx, visit: &VisitRow, kind: &str) -> R<()> {
    let id = new_id("ses");
    let (packet, secrets) = match build_packet(tx, ctx, visit, kind, &id) {
        Ok(p) => p,
        Err(EngineError::Unprocessable(msg, _)) => {
            return finish_run(tx, &ctx.run.id, "failed", Some(&msg), env.now);
        }
        Err(e) => return Err(e),
    };
    let runner = packet.get("runner").and_then(Value::as_str).map(str::to_string);
    // The runner file the run started with, so placement does not follow later edits.
    let spec = runner
        .as_deref()
        .and_then(|r| ctx.snap.runners.get(r))
        .map(Value::to_string);
    tx.execute(
        "INSERT INTO sessions (id, run_id, visit_id, kind, runner, status, packet, secrets, created_at, runner_spec,
                               factory_id)
         VALUES (?1, ?2, ?3, ?4, ?5, 'ready', ?6, ?7, ?8, ?9, ?10)",
        params![
            id,
            ctx.run.id,
            visit.id,
            kind,
            runner,
            packet.to_string(),
            json!(secrets).to_string(),
            env.now,
            spec,
            ctx.run.factory
        ],
    )?;
    touch(tx, &ctx.run.id, env.now)
}

// ---- sessions ------------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(crate) struct SessionRow {
    pub(crate) id: String,
    pub(crate) run_id: String,
    /// None for a task scorer's session.
    pub(crate) visit_id: Option<i64>,
    pub(crate) kind: String,
    status: String,
    pub(crate) attempt: i64,
    packet: Value,
    secrets: Vec<String>,
    lease_id: Option<String>,
    machine_id: Option<String>,
}

fn load_session(tx: &Transaction, id: &str) -> R<SessionRow> {
    tx.query_row(
        "SELECT id, run_id, visit_id, kind, status, attempt, packet, secrets, lease_id, machine_id
         FROM sessions WHERE id = ?1",
        [id],
        |r| {
            let packet: String = r.get(6)?;
            let secrets: String = r.get(7)?;
            Ok(SessionRow {
                id: r.get(0)?,
                run_id: r.get(1)?,
                visit_id: r.get(2)?,
                kind: r.get(3)?,
                status: r.get(4)?,
                attempt: r.get(5)?,
                packet: serde_json::from_str(&packet).unwrap_or(Value::Null),
                secrets: serde_json::from_str(&secrets).unwrap_or_default(),
                lease_id: r.get(8)?,
                machine_id: r.get(9)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| EngineError::NotFound(format!("no session {id}")))
}

/// The session's lease must be the live one. Anything else is a 409, and nothing is stored.
fn live_session(tx: &Transaction, id: &str, lease: &str) -> R<SessionRow> {
    let s = load_session(tx, id)?;
    let live = matches!(s.status.as_str(), "preparing" | "running")
        && s.lease_id.as_deref().is_some_and(|l| {
            // Compare without an early exit.
            l.len() == lease.len() && l.bytes().zip(lease.bytes()).fold(0u8, |a, (x, y)| a | (x ^ y)) == 0
        });
    if !live {
        return Err(EngineError::Conflict(
            "the lease is stale, unknown, or revoked; nothing was stored".into(),
        ));
    }
    Ok(s)
}

/// Fails the current attempt. The session returns to ready until the visit has failed
/// `maxAttemptsPerVisit` times; then the run fails.
fn fail_attempt(tx: &Transaction, env: &Env, session: &SessionRow, reason: &str) -> R<Accepted> {
    if session.kind == "scorer" {
        // A judge's failure stays with its score; the run does not move.
        return crate::score::fail_attempt(tx, env, session, reason);
    }
    let ctx = load_ctx(tx, &session.run_id)?;
    let visit_id = session
        .visit_id
        .ok_or_else(|| EngineError::Conflict(format!("session {} has no visit", session.id)))?;
    tx.execute(
        "UPDATE stage_visits SET attempts = attempts + 1 WHERE id = ?1",
        [visit_id],
    )?;
    let visit = load_visit(tx, visit_id)?;
    let reason = crate::runs::truncate(reason, 2000);
    if visit.attempts >= ctx.run.max_attempts {
        tx.execute(
            "UPDATE sessions SET status = 'failed', error = ?2, lease_id = NULL, lease_expires_at = NULL,
                                 finished_at = ?3 WHERE id = ?1",
            params![session.id, reason, env.now],
        )?;
        let why = format!(
            "stage `{}` failed {} attempt(s) (maxAttemptsPerVisit); last: {reason}",
            visit.stage, visit.attempts
        );
        finish_run(tx, &ctx.run.id, "failed", Some(&why), env.now)?;
        return Ok(Accepted {
            session_id: session.id.clone(),
            outcome: "failed".into(),
            detail: Some(why),
            run_status: "failed".into(),
        });
    }
    tx.execute(
        "UPDATE sessions SET status = 'ready', error = ?2, lease_id = NULL, lease_expires_at = NULL WHERE id = ?1",
        params![session.id, reason],
    )?;
    touch(tx, &ctx.run.id, env.now)?;
    Ok(Accepted {
        session_id: session.id.clone(),
        outcome: "retry".into(),
        detail: Some(reason),
        run_status: ctx.run.status,
    })
}

/// Fails a session the server just handed out, when its git credentials could not be minted
/// (phase 10). The attempt counts, as any other failure does.
pub fn fail_claimed(tx: &Transaction, env: &Env, session: &str, lease: &str, reason: &str) -> R<Accepted> {
    let s = live_session(tx, session, lease)?;
    fail_attempt(tx, env, &s, reason)
}

pub fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &s[..end])
}

/// Expires leases that missed their heartbeat, and fails runs past `maxWallClockMinutes`. Time
/// spent waiting at a gate does not count, so a gated run never times out while it waits.
pub fn tick(tx: &Transaction, env: &Env) -> R<()> {
    let expired: Vec<String> = {
        let mut st = tx.prepare(
            "SELECT id FROM sessions WHERE status IN ('preparing', 'running') AND lease_expires_at < ?1
             ORDER BY created_at",
        )?;
        st.query_map([env.now], |r| r.get(0))?.collect::<Result<_, _>>()?
    };
    for id in expired {
        let s = load_session(tx, &id)?;
        fail_attempt(tx, env, &s, "the lease expired without a heartbeat")?;
    }
    let late: Vec<(String, i64)> = {
        let mut st = tx.prepare(
            "SELECT id, max_wall_clock_minutes FROM runs WHERE status = 'running'
             AND created_at + gated_ms + max_wall_clock_minutes * 60000 < ?1",
        )?;
        st.query_map([env.now], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?
    };
    for (id, minutes) in late {
        finish_run(
            tx,
            &id,
            "failed",
            Some(&format!("maxWallClockMinutes ({minutes}) passed")),
            env.now,
        )?;
    }
    Ok(())
}

/// A claimed session, as `claimSession` returns it.
pub struct Claim {
    pub session_id: String,
    pub lease_id: String,
    pub lease_expires_at: i64,
    pub kind: String,
    pub run_id: String,
    /// The factory the session's run belongs to.
    pub factory: String,
    pub stage: String,
    pub attempt: i64,
    pub packet: Value,
    pub secrets: BTreeMap<String, String>,
    pub missing_secrets: Vec<String>,
    pub mcp_servers: Value,
    /// The resolved runner name; `host` for a session with no runner.
    pub runner: String,
    /// `runners/<name>.yaml` from the run's snapshot, when the session has a runner.
    pub runner_spec: Option<Value>,
    /// A job without a runner file has no OS requirement.
    pub host_os: Option<String>,
}

/// What `claimSession` found.
pub enum ClaimOutcome {
    /// Nothing is ready for these runner names.
    Empty,
    Claimed(Box<Claim>),
    /// Every ready session for these names needs a platform this machine does not run. The
    /// oldest stays ready, with the reason in its `error`, and no attempt is used.
    Refused {
        session_id: String,
        runner: String,
        detail: String,
    },
}

/// Why `provider` cannot run a session whose runner file is `spec`, if it cannot. The `docker`
/// provider runs Linux images only, so it refuses a runner file for macOS or Windows or one that
/// asks for `capabilities.computerUse`. A `host` runner takes them all and checks the OS and
/// capabilities it advertised itself (phase 8).
pub fn provider_refuses(provider: &str, runner: &str, spec: Option<&Value>) -> Option<String> {
    let Some(spec) = spec else {
        return (provider != "host")
            .then(|| format!("the session has no runner file for `{runner}`, and a `{provider}` runner needs one"));
    };
    let platform = spec.get("platform");
    let os = platform.and_then(|p| p.get("os")).and_then(Value::as_str).unwrap_or(
        if platform.and_then(|p| p.get("mac")).is_some() {
            "macos"
        } else {
            "linux"
        },
    );
    // Phase 8: a host runner may run macOS, Windows and computer-use sessions; it checks the
    // OS and capability it advertised itself and fails the attempt on a mismatch. A container
    // provider runs linux images only.
    if provider == "host" {
        return None;
    }
    if os != "linux" {
        return Some(format!(
            "runners/{runner}.yaml asks for {os}; a `{provider}` runner executes linux runners only, so it refuses the session"
        ));
    }
    if spec
        .pointer("/capabilities/computerUse")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return Some(format!(
            "runners/{runner}.yaml asks for capabilities.computerUse, which no `{provider}` runner provides"
        ));
    }
    if provider == "docker"
        && spec
            .pointer("/platform/linux/dockerImage")
            .and_then(Value::as_str)
            .is_none_or(|i| i.trim().is_empty())
    {
        return Some(format!("runners/{runner}.yaml names no platform.linux.dockerImage"));
    }
    None
}

/// Why a machine whose registered capabilities are `caps` cannot run a session whose runner
/// file is `spec`: another OS, architecture or macOS version, or computer use it did not
/// register. A machine that registered no `os` is not checked here; its runner checks itself.
pub fn machine_refuses(caps: &Value, runner: &str, spec: Option<&Value>) -> Option<String> {
    spec?;
    let have_os = caps.get("os").and_then(Value::as_str)?;
    let platform = spec.and_then(|s| s.get("platform"));
    let os = platform.and_then(|p| p.get("os")).and_then(Value::as_str).unwrap_or(
        if platform.and_then(|p| p.get("mac")).is_some() {
            "macos"
        } else {
            "linux"
        },
    );
    if os != have_os {
        return Some(format!(
            "runners/{runner}.yaml asks for {os}, and the machine that asked registered {have_os}"
        ));
    }
    if let (Some(want), Some(have)) = (
        platform.and_then(|p| p.get("arch")).and_then(Value::as_str),
        caps.get("arch").and_then(Value::as_str),
    ) && want != have
    {
        return Some(format!(
            "runners/{runner}.yaml asks for {want}, and the machine that asked registered {have}"
        ));
    }
    if os == "macos"
        && let Some(v) = platform.and_then(|p| p.pointer("/mac/version"))
    {
        let want = v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string());
        match caps.get("macVersion").and_then(Value::as_str) {
            Some(have) if have == want || have.starts_with(&format!("{want}.")) => {}
            Some(have) => {
                return Some(format!(
                    "runners/{runner}.yaml asks for macOS {want}, and the machine that asked registered {have}"
                ));
            }
            None => {
                return Some(format!(
                    "runners/{runner}.yaml asks for macOS {want}, and the machine that asked registered no version"
                ));
            }
        }
    }
    let wants_cu = spec
        .and_then(|s| s.pointer("/capabilities/computerUse"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if wants_cu && !caps.get("computerUse").and_then(Value::as_bool).unwrap_or(false) {
        return Some(format!(
            "runners/{runner}.yaml asks for capabilities.computerUse, which the machine that asked did not register"
        ));
    }
    None
}

/// Gives the oldest ready session for one of `names` to `machine`, whose provider is
/// `provider`. The name `host` also serves sessions whose resolved runner is unset. The session
/// starts in `preparing`; the runner moves it to `running` with `heartbeatSession`.
/// The auth secret a session may run without, because its harness signs in with the login of
/// the user who runs this server: see [`Env::local_login`].
pub fn local_login_secret<'p>(env: &Env, provider: &str, packet: &'p Value) -> Option<&'p str> {
    (env.local_login
        && provider == "host"
        && packet.pointer("/harness/type").and_then(Value::as_str) == Some("claude-code")
        && packet.pointer("/harness/auth/source").and_then(Value::as_str) == Some("secret"))
    .then(|| packet.pointer("/harness/auth/secretName").and_then(Value::as_str))
    .flatten()
}

pub fn claim(
    tx: &Transaction,
    env: &Env,
    names: &[(String, String)],
    machine: &str,
    provider: &str,
) -> R<ClaimOutcome> {
    let pairs: Vec<Value> = names.iter().map(|(f, n)| json!([f, n])).collect();
    // Sessions of removed or disabled factories stay where they are; disabled factories finish
    // their running runs, so only removal stops claims.
    // The machine's registered platform (phase 8), so it is never handed a session it would
    // refuse. A machine that registered no `os` checks the platform itself.
    let caps: Value = tx
        .query_row(
            "SELECT capabilities FROM runner_machines WHERE id = ?1",
            [machine],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten()
        .and_then(|c| serde_json::from_str(&c).ok())
        .unwrap_or(Value::Null);
    // Oldest first. A session this machine cannot run is skipped, with the reason in its
    // `error`, so it never holds back the sessions behind it.
    let rows: Vec<(String, Option<String>, Option<String>, String)> = {
        let mut st = tx.prepare(
            "SELECT s.id, s.runner, s.runner_spec, s.factory_id FROM sessions s
             JOIN runs r ON r.id = s.run_id JOIN factories f ON f.id = s.factory_id
             WHERE s.status = 'ready' AND f.removed_at IS NULL
               AND (?2 = 'docker' OR ifnull(json_extract(s.packet, '$.grounding'), 0) = 0)
               AND (r.status = 'running' OR (s.kind = 'scorer' AND r.status IN ('gated', 'done')))
               AND EXISTS (SELECT 1 FROM json_each(?1) p
                           WHERE json_extract(p.value, '$[0]') = s.factory_id
                             AND json_extract(p.value, '$[1]') = COALESCE(s.runner, 'host'))
             ORDER BY s.created_at, s.rowid",
        )?;
        st.query_map(params![Value::Array(pairs).to_string(), provider], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?
        .collect::<Result<_, _>>()?
    };
    let mut first_refusal: Option<(String, String, String)> = None;
    let mut chosen: Option<(String, String, String, Option<Value>)> = None;
    for (id, runner, spec, factory) in rows {
        let runner = runner.unwrap_or_else(|| HOST_RUNNER.to_string());
        let spec: Option<Value> = spec.and_then(|s| serde_json::from_str(&s).ok());
        let refusal = provider_refuses(provider, &runner, spec.as_ref())
            .or_else(|| machine_refuses(&caps, &runner, spec.as_ref()));
        match refusal {
            Some(detail) => {
                tx.execute(
                    "UPDATE sessions SET error = ?2 WHERE id = ?1 AND error IS NOT ?2",
                    params![id, detail],
                )?;
                first_refusal.get_or_insert((id, runner, detail));
            }
            None => {
                chosen = Some((id, factory, runner, spec));
                break;
            }
        }
    }
    let Some((id, factory, runner, spec)) = chosen else {
        return Ok(match first_refusal {
            Some((session_id, runner, detail)) => ClaimOutcome::Refused {
                session_id,
                runner,
                detail,
            },
            None => ClaimOutcome::Empty,
        });
    };
    let lease = new_lease();
    let expires = env.now + env.lease_ms;
    tx.execute(
        "UPDATE sessions SET status = 'preparing', attempt = attempt + 1, lease_id = ?2, lease_expires_at = ?3,
                             machine_id = ?4, claimed_at = ?5, started_at = NULL, placement = NULL,
                             exit_code = NULL, result = NULL
         WHERE id = ?1",
        params![id, lease, expires, machine, env.now],
    )?;
    tx.execute(
        "UPDATE runner_machines SET last_session = ?2, last_seen_at = ?3 WHERE id = ?1",
        params![machine, id, env.now],
    )?;
    let s = load_session(tx, &id)?;
    touch(tx, &s.run_id, env.now)?;
    let mut secrets = BTreeMap::new();
    let mut missing = Vec::new();
    let login_secret = local_login_secret(env, provider, &s.packet);
    for name in &s.secrets {
        match (env.secret)(name) {
            Some(v) => {
                secrets.insert(name.clone(), v);
            }
            // The harness CLI uses its own login on this machine.
            None if login_secret == Some(name.as_str()) => {}
            None => missing.push(name.clone()),
        }
    }
    // `${secret:NAME}` in MCP headers and env, for declared secrets only.
    let mut mcp = s.packet.get("mcpServers").cloned().unwrap_or(json!({}));
    substitute_secrets(&mut mcp, &secrets);
    Ok(ClaimOutcome::Claimed(Box::new(Claim {
        session_id: s.id.clone(),
        lease_id: lease,
        lease_expires_at: expires,
        kind: s.kind.clone(),
        run_id: s.run_id.clone(),
        factory,
        stage: s.packet.get("stage").and_then(Value::as_str).unwrap_or("").into(),
        attempt: s.attempt,
        packet: s.packet,
        secrets,
        missing_secrets: missing,
        mcp_servers: mcp,
        runner,
        runner_spec: spec,
        host_os: caps["os"].as_str().map(str::to_owned),
    })))
}

fn substitute_secrets(v: &mut Value, secrets: &BTreeMap<String, String>) {
    match v {
        Value::String(s) => {
            for name in validate::secret_refs(s) {
                if let Some(value) = secrets.get(&name) {
                    *s = s.replace(&format!("${{secret:{name}}}"), value);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| substitute_secrets(x, secrets)),
        Value::Object(o) => o.values_mut().for_each(|x| substitute_secrets(x, secrets)),
        _ => {}
    }
}

/// Who a live session's cloud tokens are for, and the providers its packet names.
pub struct CloudSubject {
    pub factory: String,
    pub run_id: String,
    pub stage: String,
    pub worker: String,
    pub session: String,
    pub attempt: i64,
    pub kind: String,
    pub cloud: Value,
}

/// For `renewCloudIdentity`: the session must hold this lease and its packet must name `cloud`.
pub fn cloud_subject(tx: &Transaction, session: &str, lease: &str) -> R<CloudSubject> {
    let s = live_session(tx, session, lease)?;
    let Some(cloud) = s.packet.get("cloud").filter(|c| c.is_object()).cloned() else {
        return Err(EngineError::Conflict(
            "the session's packet names no cloud providers".into(),
        ));
    };
    let factory: String = tx.query_row(
        "SELECT ifnull(factory_id, '') FROM sessions WHERE id = ?1",
        [&s.id],
        |r| r.get(0),
    )?;
    let text = |k: &str| s.packet.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    Ok(CloudSubject {
        factory,
        run_id: s.run_id.clone(),
        stage: text("stage"),
        worker: text("worker"),
        session: s.id.clone(),
        attempt: s.attempt,
        kind: s.kind.clone(),
        cloud,
    })
}

/// What a heartbeat reports besides the lease.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Heartbeat {
    pub lease_id: String,
    /// `running` once the workspace and container are ready and the agent starts.
    #[serde(default)]
    pub status: Option<String>,
    /// Where the session runs, such as the image digest. Replaces the stored placement.
    #[serde(default)]
    pub placement: Option<Map<String, Value>>,
}

/// Extends the lease, and records a move to `running` and the placement when the runner sends
/// them. Returns the new expiry and the session's status.
pub fn heartbeat(tx: &Transaction, env: &Env, session: &str, hb: &Heartbeat) -> R<(i64, String)> {
    let s = live_session(tx, session, &hb.lease_id)?;
    let mut status = s.status.clone();
    match hb.status.as_deref() {
        None => {}
        Some("running") => {
            if status == "preparing" {
                tx.execute(
                    "UPDATE sessions SET status = 'running', started_at = ?2 WHERE id = ?1",
                    params![s.id, env.now],
                )?;
                status = "running".into();
            }
        }
        Some(other) => {
            return Err(EngineError::BadRequest(format!(
                "status `{other}` is not one a runner reports; send `running`"
            )));
        }
    }
    if let Some(p) = &hb.placement {
        tx.execute(
            "UPDATE sessions SET placement = ?2 WHERE id = ?1",
            params![s.id, Value::Object(p.clone()).to_string()],
        )?;
    }
    let expires = env.now + env.lease_ms;
    tx.execute(
        "UPDATE sessions SET lease_expires_at = ?2 WHERE id = ?1",
        params![s.id, expires],
    )?;
    if let Some(m) = &s.machine_id {
        tx.execute(
            "UPDATE runner_machines SET last_seen_at = ?2 WHERE id = ?1",
            params![m, env.now],
        )?;
    }
    Ok((expires, status))
}

/// Stores a redacted log chunk. Returns the stored sequence number and whether it was a repeat.
pub fn append_log(
    tx: &Transaction,
    env: &Env,
    session: &str,
    lease: &str,
    runner_seq: i64,
    chunk: &str,
) -> R<(i64, bool)> {
    let s = live_session(tx, session, lease)?;
    let existing: Option<i64> = tx
        .query_row(
            "SELECT seq FROM session_logs WHERE session_id = ?1 AND attempt = ?2 AND runner_seq = ?3",
            params![s.id, s.attempt, runner_seq],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(seq) = existing {
        return Ok((seq, true));
    }
    let text = Redactor::new(&s.secrets, env.secret).text(chunk);
    let seq: i64 = tx.query_row(
        "SELECT COALESCE(MAX(seq), 0) + 1 FROM session_logs WHERE session_id = ?1",
        [&s.id],
        |r| r.get(0),
    )?;
    tx.execute(
        "INSERT INTO session_logs (session_id, seq, attempt, runner_seq, chunk, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![s.id, seq, s.attempt, runner_seq, text, env.now],
    )?;
    Ok((seq, false))
}

/// `next` must be an outgoing edge. `end` counts only where the stage declares an edge to it.
fn valid_next(next: &str, edges: &[Edge]) -> bool {
    edges.iter().any(|e| e.target == next)
}

/// Stores a session's result and moves the run.
pub fn submit_result(tx: &Transaction, env: &Env, session: &str, req: &SubmitResult) -> R<Accepted> {
    let s = live_session(tx, session, &req.lease_id)?;
    if s.packet["grounding"] == true
        && (!req.pushed.is_empty()
            || req
                .result
                .as_ref()
                .is_some_and(|result| !result["pullRequest"].is_null()))
    {
        return fail_attempt(tx, env, &s, "Grounding trials cannot submit pushes or pull requests.");
    }
    if !req.pushed.is_empty() {
        crate::contrib::record_pushed(tx, env, &s.run_id, &req.pushed)?;
    }
    let redact = Redactor::new(&s.secrets, env.secret);
    let mut raw = req.result.clone();
    if let Some(r) = raw.as_mut() {
        redact.value(r);
    }
    tx.execute(
        "UPDATE sessions SET exit_code = ?2, result = ?3 WHERE id = ?1",
        params![s.id, req.exit_code, raw.as_ref().map(Value::to_string)],
    )?;
    let runner_error = req
        .error
        .as_deref()
        .map(|e| format!(": {}", redact.text(e)))
        .unwrap_or_default();
    if req.timed_out {
        return fail_attempt(tx, env, &s, &format!("the session timed out{runner_error}"));
    }
    if req.exit_code != 0 {
        return fail_attempt(tx, env, &s, &format!("exit code {}{runner_error}", req.exit_code));
    }
    let Some(raw) = raw else {
        return fail_attempt(tx, env, &s, &format!("the session wrote no result.json{runner_error}"));
    };
    if s.kind == "scorer" {
        return match crate::score::accept(tx, env, &s, &raw)? {
            Ok(()) => {
                finish_session(tx, env, &s)?;
                Ok(Accepted {
                    session_id: s.id.clone(),
                    outcome: "accepted".into(),
                    detail: None,
                    run_status: run_status(tx, &s.run_id)?,
                })
            }
            Err(e) => fail_attempt(tx, env, &s, &e),
        };
    }
    let diff = req
        .diff
        .as_deref()
        .filter(|d| !d.trim().is_empty())
        .map(|d| capped(&redact.text(d), DIFF_CAP));
    let result: SessionResult = match serde_json::from_value(raw) {
        Ok(r) => r,
        Err(e) => return fail_attempt(tx, env, &s, &format!("result.json does not match the contract: {e}")),
    };
    let mut ctx = load_ctx(tx, &s.run_id)?;
    let visit_id = s
        .visit_id
        .ok_or_else(|| EngineError::Conflict(format!("session {} has no visit", s.id)))?;
    let visit = load_visit(tx, visit_id)?;
    let edges = ctx.edges(&visit)?;
    let when_gates: Vec<String> = if matches!(visit.mode.as_str(), "start" | "solo") {
        Vec::new()
    } else {
        ctx.stage(&visit.stage)?
            .gates
            .iter()
            .filter(|g| g.when.is_some())
            .map(|g| g.name.clone())
            .collect()
    };
    let check_gates = |open: &[String]| -> Result<(), String> {
        match open.iter().find(|g| !when_gates.contains(g)) {
            Some(g) => Err(format!(
                "openGates names `{g}`, which is not a gate with a `when` on stage `{}`",
                visit.stage
            )),
            None => Ok(()),
        }
    };
    let check_next = |next: Option<&str>, required: bool| -> Result<(), String> {
        match next {
            Some(n) if !valid_next(n, &edges) => Err(format!(
                "next `{n}` is not an outgoing edge of `{}` in scope `{}`",
                visit.stage,
                ctx.bp.scope_name(visit.scope)
            )),
            None if required => Err("result.json has no `next`".into()),
            _ => Ok(()),
        }
    };
    let accepted = |run_status: &str| Accepted {
        session_id: s.id.clone(),
        outcome: "accepted".into(),
        detail: None,
        run_status: run_status.into(),
    };

    if s.kind == "routing" {
        let first = visit.routings == 0 && visit.mode != "start";
        let open: Vec<String> = if first { result.open_gates.clone() } else { Vec::new() };
        if let Err(e) = check_gates(&open).and_then(|_| check_next(result.next.as_deref(), open.is_empty())) {
            return fail_attempt(tx, env, &s, &e);
        }
        finish_session(tx, env, &s)?;
        tx.execute(
            "UPDATE stage_visits SET routings = routings + 1 WHERE id = ?1",
            [visit.id],
        )?;
        if !open.is_empty() {
            open_gates(tx, env, &ctx, &visit, &open)?;
        } else {
            follow(tx, env, &mut ctx, &visit, result.next.as_deref().unwrap_or("end"))?;
        }
        return Ok(accepted(&run_status(tx, &ctx.run.id)?));
    }

    if visit.mode == "solo" {
        finish_session(tx, env, &s)?;
        tx.execute(
            "UPDATE stage_visits SET outputs = ?2, artifacts = ?3, diff = ?4 WHERE id = ?1",
            params![
                visit.id,
                result.outputs.clone().unwrap_or_default(),
                json!(result.artifacts).to_string(),
                diff
            ],
        )?;
        if let Some(pr) = result.pull_request_url() {
            tx.execute(
                "UPDATE runs SET pull_request = ?2 WHERE id = ?1",
                params![ctx.run.id, pr],
            )?;
        }
        set_visit_status(tx, visit.id, "done", env.now)?;
        finish_run(tx, &ctx.run.id, "done", None, env.now)?;
        return Ok(accepted("done"));
    }

    // A stage session.
    let stage = ctx.stage(&visit.stage)?.clone();
    let inline = visit.mode == "inline";
    if inline {
        let opens = !result.open_gates.is_empty() || stage.gates.iter().any(|g| g.when.is_none());
        let single = matches!(stage.to.as_slice(), [only] if only.when.is_none());
        if let Err(e) =
            check_gates(&result.open_gates).and_then(|_| check_next(result.next.as_deref(), !opens && !single))
        {
            return fail_attempt(tx, env, &s, &e);
        }
    }
    finish_session(tx, env, &s)?;
    tx.execute(
        "UPDATE stage_visits SET outputs = ?2, artifacts = ?3, diff = ?4 WHERE id = ?1",
        params![
            visit.id,
            result.outputs.clone().unwrap_or_default(),
            json!(result.artifacts).to_string(),
            diff
        ],
    )?;
    if let Some(pr) = result.pull_request_url() {
        tx.execute(
            "UPDATE runs SET pull_request = ?2 WHERE id = ?1",
            params![ctx.run.id, pr],
        )?;
    }
    // Phase 10: a stage that declares `x-forge.openPullRequest` ends the contribution. The
    // server opens the request after this transaction commits.
    if s.packet["grounding"] != true
        && let Some(opr) = ctx.stage_node(&stage).pointer("/x-forge/openPullRequest").cloned()
    {
        crate::contrib::want_pull_request(tx, env, &ctx.run.id, &ctx.run.intent, &opr, &result)?;
    }
    let visit = load_visit(tx, visit.id)?;
    if inline {
        after_stage_work(
            tx,
            env,
            &mut ctx,
            &visit,
            Some((&result.open_gates, result.next.as_deref())),
        )?;
    } else {
        after_stage_work(tx, env, &mut ctx, &visit, None)?;
    }
    Ok(accepted(&run_status(tx, &ctx.run.id)?))
}

pub(crate) fn finish_session(tx: &Transaction, env: &Env, s: &SessionRow) -> R<()> {
    tx.execute(
        "UPDATE sessions SET status = 'finished', error = NULL, lease_id = NULL, lease_expires_at = NULL,
                             finished_at = ?2 WHERE id = ?1",
        params![s.id, env.now],
    )?;
    Ok(())
}

pub(crate) fn run_status(tx: &Transaction, run: &str) -> R<String> {
    Ok(tx.query_row("SELECT status FROM runs WHERE id = ?1", [run], |r| r.get(0))?)
}

// ---- operator actions ----------------------------------------------------------------------

pub fn cancel_run(tx: &Transaction, env: &Env, run: &str) -> R<()> {
    let status = run_status(tx, run).map_err(|_| EngineError::NotFound(format!("no run {run}")))?;
    if matches!(status.as_str(), "done" | "failed" | "cancelled") {
        return Err(EngineError::Conflict(format!("the run is already {status}")));
    }
    finish_run(tx, run, "cancelled", Some("cancelled by an operator"), env.now)
}

pub fn answer_gate(tx: &Transaction, env: &Env, run: &str, gate: &str, answer: &str, who: &str) -> R<()> {
    if answer.trim().is_empty() {
        return Err(EngineError::BadRequest("answer must not be empty".into()));
    }
    let mut ctx = load_ctx(tx, run)?;
    if ctx.run.status != "gated" {
        return Err(EngineError::Conflict(format!(
            "the run is {}, and has no open gate",
            ctx.run.status
        )));
    }
    let visit: VisitRow = tx
        .query_row(
            &format!(
                "SELECT {VISIT_COLS} FROM stage_visits WHERE run_id = ?1 AND status = 'gated' ORDER BY seq DESC LIMIT 1"
            ),
            [run],
            visit_row,
        )
        .optional()?
        .ok_or_else(|| EngineError::Conflict("the run has no gated visit".into()))?;
    let row: Option<(i64, Option<String>)> = tx
        .query_row(
            "SELECT id, answer FROM gates WHERE visit_id = ?1 AND name = ?2",
            params![visit.id, gate],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    match row {
        None => {
            return Err(EngineError::Conflict(format!(
                "gate `{gate}` is not open on stage `{}`",
                visit.stage
            )));
        }
        Some((_, Some(_))) => {
            return Err(EngineError::Conflict(format!("gate `{gate}` already has an answer")));
        }
        Some((id, None)) => {
            tx.execute(
                "UPDATE gates SET answer = ?2, answered_by = ?3, answered_at = ?4 WHERE id = ?1",
                params![id, answer, who, env.now],
            )?;
        }
    }
    let open: i64 = tx.query_row(
        "SELECT COUNT(*) FROM gates WHERE visit_id = ?1 AND answer IS NULL",
        [visit.id],
        |r| r.get(0),
    )?;
    if open > 0 {
        return touch(tx, run, env.now);
    }
    set_run_status(tx, run, "running", env.now)?;
    ctx.run.status = "running".into();
    let stage = ctx.stage(&visit.stage)?.clone();
    if matches!(stage.to.as_slice(), [only] if only.when.is_none()) && !stage.gates.iter().any(|g| g.when.is_some()) {
        let next = stage.to[0].target.clone();
        return follow(tx, env, &mut ctx, &visit, &next);
    }
    set_visit_status(tx, visit.id, "routing", env.now)?;
    queue_session(tx, env, &mut ctx, &visit, "routing")
}

// ---- views ---------------------------------------------------------------------------------

pub(crate) fn opt_time(v: Option<i64>) -> Option<String> {
    v.map(time)
}

pub(crate) fn put<T: Into<Value>>(m: &mut Map<String, Value>, k: &str, v: Option<T>) {
    if let Some(v) = v {
        m.insert(k.into(), v.into());
    }
}

/// A run's summary fields, as in `RunSummary`.
pub(crate) fn summary(tx: &rusqlite::Connection, run: &str) -> R<Map<String, Value>> {
    let row = tx
        .query_row(
            "SELECT id, status, reason, intent, stage_visits, pull_request, created_at, updated_at, finished_at,
                    (SELECT stage FROM stage_visits v WHERE v.run_id = runs.id AND v.mode != 'start'
                     ORDER BY seq DESC LIMIT 1), ifnull(factory_id, ''), origin, scoring_blocked
             FROM runs WHERE id = ?1",
            [run],
            |r| {
                let mut m = Map::new();
                m.insert("id".into(), Value::String(r.get(0)?));
                m.insert("factory".into(), Value::String(r.get(10)?));
                m.insert("status".into(), Value::String(r.get(1)?));
                put(&mut m, "reason", r.get::<_, Option<String>>(2)?);
                m.insert("intent".into(), Value::String(r.get(3)?));
                put(&mut m, "stage", r.get::<_, Option<String>>(9)?);
                m.insert("stageVisits".into(), Value::from(r.get::<_, i64>(4)?));
                put(&mut m, "pullRequest", r.get::<_, Option<String>>(5)?);
                m.insert("createdAt".into(), Value::String(time(r.get(6)?)));
                m.insert("updatedAt".into(), Value::String(time(r.get(7)?)));
                put(&mut m, "finishedAt", opt_time(r.get(8)?));
                put(&mut m, "scoringBlocked", r.get::<_, Option<String>>(12)?);
                let origin: Option<Origin> = r
                    .get::<_, Option<String>>(11)?
                    .and_then(|o| serde_json::from_str(&o).ok());
                match origin {
                    Some(o) if o.benchmark.is_some() => {
                        m.insert("trial".into(), o.view());
                    }
                    Some(o) => {
                        m.insert("automation".into(), Value::String(o.automation.clone()));
                        m.insert("trigger".into(), o.view());
                    }
                    None => {}
                }
                Ok(m)
            },
        )
        .optional()?;
    row.ok_or_else(|| EngineError::NotFound(format!("no run {run}")))
}

/// The `RunList` view: the newest runs of `factory`.
pub fn list_runs(conn: &rusqlite::Connection, factory: &str, limit: i64) -> R<Value> {
    let ids: Vec<String> = {
        let mut st =
            conn.prepare("SELECT id FROM runs WHERE factory_id = ?1 ORDER BY created_at DESC, rowid DESC LIMIT ?2")?;
        st.query_map(params![factory, limit], |r| r.get(0))?
            .collect::<Result<_, _>>()?
    };
    let runs = ids
        .iter()
        .map(|id| summary(conn, id).map(Value::Object))
        .collect::<R<Vec<_>>>()?;
    Ok(json!({ "runs": runs }))
}

/// The `Run` view.
#[allow(clippy::type_complexity)]
pub fn run_view(conn: &rusqlite::Connection, run: &str, now: i64) -> R<Value> {
    let mut m = summary(conn, run)?;
    let (hash, root, commit, repos, maxv, maxa, maxm, created, finished, used): (
        String,
        String,
        Option<String>,
        String,
        i64,
        i64,
        i64,
        i64,
        Option<i64>,
        i64,
    ) = conn.query_row(
        "SELECT s.content_hash, s.root, s.git_commit, r.repositories, r.max_stage_visits, r.max_attempts_per_visit,
                r.max_wall_clock_minutes, r.created_at, r.finished_at, r.stage_visits
         FROM runs r JOIN factory_snapshots s ON s.id = r.snapshot_id WHERE r.id = ?1",
        [run],
        |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
                r.get(8)?,
                r.get(9)?,
            ))
        },
    )?;
    let mut snap = Map::new();
    snap.insert("hash".into(), Value::String(hash));
    snap.insert("root".into(), Value::String(root));
    put(&mut snap, "gitCommit", commit);
    m.insert("snapshot".into(), Value::Object(snap));
    let elapsed = (finished.unwrap_or(now) - created).max(0) / 60_000;
    m.insert(
        "budget".into(),
        json!({
            "maxStageVisits": maxv,
            "maxAttemptsPerVisit": maxa,
            "maxWallClockMinutes": maxm,
            "stageVisits": used,
            "elapsedMinutes": elapsed,
        }),
    );
    m.insert("repositories".into(), serde_json::from_str(&repos).unwrap_or(json!([])));

    // Gates by visit.
    let mut gates: HashMap<i64, Vec<Value>> = HashMap::new();
    {
        let mut st = conn.prepare(
            "SELECT g.visit_id, g.name, g.position, g.prompt, g.outputs, g.opened_at, g.answer, g.answered_by, g.answered_at
             FROM gates g JOIN stage_visits v ON v.id = g.visit_id WHERE v.run_id = ?1 ORDER BY g.visit_id, g.position",
        )?;
        let rows = st.query_map([run], |r| {
            let mut g = Map::new();
            g.insert("name".into(), Value::String(r.get(1)?));
            g.insert("position".into(), Value::from(r.get::<_, i64>(2)?));
            g.insert("prompt".into(), Value::String(r.get(3)?));
            g.insert("outputs".into(), Value::String(r.get(4)?));
            g.insert("openedAt".into(), Value::String(time(r.get(5)?)));
            put(&mut g, "answer", r.get::<_, Option<String>>(6)?);
            put(&mut g, "answeredBy", r.get::<_, Option<String>>(7)?);
            put(&mut g, "answeredAt", opt_time(r.get(8)?));
            Ok((r.get::<_, i64>(0)?, Value::Object(g)))
        })?;
        for row in rows {
            let (v, g) = row?;
            gates.entry(v).or_default().push(g);
        }
    }
    // Scores by visit (task scores under 0), and every scoring decision.
    let (mut visit_scores, all_scores, scoring) = crate::score::views(conn, run)?;
    let mut seq_of: HashMap<i64, (i64, String)> = HashMap::new();
    let mut visits = Vec::new();
    let mut open_gates = Vec::new();
    {
        let mut st = conn.prepare(
            "SELECT id, seq, scope_name, stage, worker, runner, mode, status, attempts, outputs, artifacts, next,
                    length(CAST(diff AS BLOB))
             FROM stage_visits WHERE run_id = ?1 ORDER BY seq",
        )?;
        let rows = st.query_map([run], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, i64>(8)?,
                r.get::<_, Option<String>>(9)?,
                r.get::<_, String>(10)?,
                r.get::<_, Option<String>>(11)?,
                r.get::<_, Option<i64>>(12)?,
            ))
        })?;
        for row in rows {
            let (id, seq, scope, stage, worker, runner, mode, status, attempts, outputs, artifacts, next, diff_bytes) =
                row?;
            seq_of.insert(id, (seq, stage.clone()));
            let vg = gates.remove(&id).unwrap_or_default();
            if status == "gated" {
                for g in &vg {
                    if g.get("answer").is_none() {
                        open_gates.push(json!({
                            "visit": seq,
                            "stage": stage,
                            "name": g["name"],
                            "prompt": g["prompt"],
                            "outputs": g["outputs"],
                        }));
                    }
                }
            }
            let mut v = Map::new();
            v.insert("seq".into(), Value::from(seq));
            v.insert("scope".into(), Value::String(scope));
            v.insert("stage".into(), Value::String(stage));
            v.insert("worker".into(), Value::String(worker));
            put(&mut v, "runner", runner);
            v.insert("mode".into(), Value::String(mode));
            v.insert("status".into(), Value::String(status));
            v.insert("attempts".into(), Value::from(attempts));
            put(&mut v, "outputs", outputs);
            v.insert(
                "artifacts".into(),
                serde_json::from_str(&artifacts).unwrap_or(json!([])),
            );
            put(&mut v, "next", next);
            if let Some(n) = diff_bytes.filter(|n| *n > 0) {
                v.insert("diffBytes".into(), Value::from(n));
            }
            v.insert("gates".into(), Value::Array(vg));
            v.insert(
                "scores".into(),
                Value::Array(visit_scores.remove(&id).unwrap_or_default()),
            );
            visits.push(Value::Object(v));
        }
    }
    let mut sessions = Vec::new();
    let mut packet: Option<Value> = None;
    {
        let mut st = conn.prepare(
            "SELECT s.id, s.kind, s.visit_id, s.status, s.attempt, s.runner, m.machine, s.lease_expires_at, s.exit_code,
                    s.error, s.created_at, s.finished_at, s.packet, s.claimed_at, s.started_at, s.placement
             FROM sessions s LEFT JOIN runner_machines m ON m.id = s.machine_id
             WHERE s.run_id = ?1 ORDER BY s.created_at, s.rowid",
        )?;
        let rows = st.query_map([run], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<i64>>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, Option<i64>>(7)?,
                r.get::<_, Option<i32>>(8)?,
                r.get::<_, Option<String>>(9)?,
                r.get::<_, i64>(10)?,
                r.get::<_, Option<i64>>(11)?,
                r.get::<_, String>(12)?,
                r.get::<_, Option<i64>>(13)?,
                r.get::<_, Option<i64>>(14)?,
                r.get::<_, Option<String>>(15)?,
            ))
        })?;
        for row in rows {
            let (
                id,
                kind,
                visit,
                status,
                attempt,
                runner,
                machine,
                lease,
                exit,
                error,
                created,
                finished,
                p,
                claimed,
                started,
                placement,
            ) = row?;
            let (seq, stage) = visit
                .and_then(|v| seq_of.get(&v).cloned())
                .unwrap_or((0, String::new()));
            // The packet shown is the run's own work; a judge's packet stays on its session.
            if kind != "scorer" && matches!(status.as_str(), "ready" | "preparing" | "running") {
                packet = serde_json::from_str(&p).ok();
            }
            let mut s = Map::new();
            s.insert("id".into(), Value::String(id));
            s.insert("kind".into(), Value::String(kind));
            s.insert("visit".into(), Value::from(seq));
            s.insert("stage".into(), Value::String(stage));
            s.insert("status".into(), Value::String(status));
            s.insert("attempt".into(), Value::from(attempt));
            put(&mut s, "runner", runner);
            put(&mut s, "machine", machine);
            put(&mut s, "leaseExpiresAt", opt_time(lease));
            put(&mut s, "exitCode", exit);
            put(&mut s, "error", error);
            s.insert("createdAt".into(), Value::String(time(created)));
            put(&mut s, "claimedAt", opt_time(claimed));
            put(&mut s, "startedAt", opt_time(started));
            put(&mut s, "finishedAt", opt_time(finished));
            put(
                &mut s,
                "placement",
                placement.and_then(|p| serde_json::from_str::<Value>(&p).ok()),
            );
            sessions.push(Value::Object(s));
        }
    }
    m.insert("visits".into(), Value::Array(visits));
    m.insert("sessions".into(), Value::Array(sessions));
    m.insert("openGates".into(), Value::Array(open_gates));
    m.insert("scores".into(), Value::Array(all_scores));
    m.insert("scoring".into(), Value::Array(scoring));
    m.insert(
        "contributions".into(),
        Value::Array(crate::contrib::for_run(conn, run)?),
    );
    put(&mut m, "packet", packet);
    Ok(Value::Object(m))
}

/// The `SessionLog` view.
pub fn session_log(conn: &rusqlite::Connection, session: &str, after: i64) -> R<Value> {
    let status: String = conn
        .query_row("SELECT status FROM sessions WHERE id = ?1", [session], |r| r.get(0))
        .optional()?
        .ok_or_else(|| EngineError::NotFound(format!("no session {session}")))?;
    let mut st = conn.prepare(
        "SELECT seq, attempt, chunk, created_at FROM session_logs WHERE session_id = ?1 AND seq > ?2 ORDER BY seq LIMIT 1000",
    )?;
    let chunks: Vec<Value> = st
        .query_map(params![session, after], |r| {
            Ok(json!({
                "seq": r.get::<_, i64>(0)?,
                "attempt": r.get::<_, i64>(1)?,
                "text": r.get::<_, String>(2)?,
                "createdAt": time(r.get(3)?),
            }))
        })?
        .collect::<Result<_, _>>()?;
    let last = chunks.last().and_then(|c| c["seq"].as_i64()).unwrap_or(after);
    Ok(json!({ "sessionId": session, "status": status, "chunks": chunks, "last": last }))
}
