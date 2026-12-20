//! Scoring (phase 6): grades finished work with the factory's scorers.
//!
//! `scoreRun` picks the scorers that target a stored visit (stage and worker scorers) or a run
//! that is `done` (task scorers), decides once whether to sample each one, stores that decision,
//! and queues one scorer session for each scorer it sampled. The judge's `result.json` names one
//! of the scorer's labels; the server stores that label and its score as a `scores` row. Scoring
//! never moves the run.
//!
//! Scorer files come from the factory's tree when `scoreRun` is called. A scorer resolves its
//! model, runner and MCP servers from the scorer file, then `scorerDefaults`, never
//! `workerDefaults`. It has no harness, so its session uses the `default` executor. Its secrets
//! are its own file's list, else `scorerDefaults.secrets`, filtered by the root allowlist.

use crate::packet;
use crate::resolve::{self, Agent, Resolved};
use crate::runs::{self, Accepted, EngineError, Env, R, SessionRow, diagnostic, new_id};
use crate::validate::Checked;
use rusqlite::{OptionalExtension, Transaction, params};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

/// The most log text a judge's packet carries: the end of the scored session's log.
pub const MAX_LOG_BYTES: usize = 100_000;

/// What a scorer grades.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Stages(Vec<String>),
    Workers(Vec<String>),
    Task,
}

impl Target {
    fn name(&self) -> &'static str {
        match self {
            Target::Stages(_) => "stage",
            Target::Workers(_) => "worker",
            Target::Task => "task",
        }
    }
}

/// A scorer file, resolved against `factory.yaml`.
#[derive(Debug, Clone)]
pub struct Scorer {
    pub name: String,
    pub slug: String,
    pub file: String,
    pub target: Target,
    pub labels: Vec<Value>,
    pub passing_score: f64,
    pub sampling_rate: f64,
    pub rubric: String,
    pub resolved: Resolved,
    /// The runner file the judge is placed by, when it names a runner.
    pub runner_spec: Option<Value>,
    /// The model API hosts the judge reaches whatever its network policy says.
    pub model_hosts: Vec<String>,
}

fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default()
}

fn non_empty(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
}

/// The factory's scorers. The factory must validate, as for `createRun`.
pub fn scorers(checked: &Checked) -> R<Vec<Scorer>> {
    if !checked.report.valid {
        let errors: Vec<_> = checked
            .report
            .diagnostics
            .iter()
            .filter(|d| d.severity == crate::diagnostics::Severity::Error)
            .cloned()
            .collect();
        return Err(EngineError::Unprocessable(
            format!("the factory has {} error(s); run forge validate", errors.len()),
            errors,
        ));
    }
    let factory = checked.tree.factory_value().cloned().unwrap_or(Value::Null);
    let files = checked.tree.scorers.iter().filter_map(|sc| {
        let md = sc.data.as_ref()?;
        Some((sc.id.as_str(), sc.file.as_str(), &md.front.value, md.body.as_str()))
    });
    build(&factory, files, |r| {
        checked
            .tree
            .runners
            .iter()
            .find(|x| x.id == r)
            .and_then(|x| x.data.as_ref())
            .map(|d| d.value.clone())
    })
}

/// The scorers a run's snapshot holds, with the snapshot's factory and runner files.
pub fn scorers_in(snap: &crate::snapshot::Snapshot) -> R<Vec<Scorer>> {
    let files = snap
        .scorers
        .iter()
        .map(|(slug, f)| (slug.as_str(), f.file.as_str(), &f.front, f.body.as_str()));
    build(&snap.factory, files, |r| snap.runners.get(r).cloned())
}

/// Scorers from `(slug, file, front matter, rubric)` items.
fn build<'a>(
    factory: &Value,
    files: impl Iterator<Item = (&'a str, &'a str, &'a Value, &'a str)>,
    runner_file: impl Fn(&str) -> Option<Value>,
) -> R<Vec<Scorer>> {
    let empty = Map::new();
    let defaults = factory
        .get("scorerDefaults")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let allowlist = strings(factory.get("secrets"));
    let mut out = Vec::new();
    for (slug, file, front, rubric) in files {
        let front = front.as_object().unwrap_or(&empty);
        let name = non_empty(front.get("name")).unwrap_or_else(|| slug.to_string());
        let target = if let Some(w) = front.get("workers") {
            Target::Workers(strings(Some(w)))
        } else if let Some(s) = front.get("stages") {
            Target::Stages(strings(Some(s)))
        } else {
            Target::Task
        };
        let model = non_empty(front.get("model"))
            .or_else(|| non_empty(defaults.get("model")))
            .ok_or_else(|| {
                let msg = format!("scorer `{name}` has no model; set model or scorerDefaults.model");
                EngineError::Unprocessable(msg.clone(), vec![diagnostic("scorer-model", file, "", msg)])
            })?;
        let runner = non_empty(front.get("runner")).or_else(|| non_empty(defaults.get("runner")));
        // The scorer file's own list replaces `scorerDefaults.secrets`, as a worker's does
        // `workerDefaults.secrets`; with neither, a judge gets none.
        let mut secrets = strings(front.get("secrets").or_else(|| defaults.get("secrets")));
        secrets.retain(|s| allowlist.contains(s));
        let mut seen = std::collections::HashSet::new();
        secrets.retain(|s| seen.insert(s.clone()));
        let mcp_servers = front
            .get("mcpServers")
            .or_else(|| defaults.get("mcpServers"))
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let network_policy = factory.get("networkPolicy").filter(|v| v.is_object()).cloned();
        let runner_spec = runner.as_deref().and_then(&runner_file);
        out.push(Scorer {
            name: name.clone(),
            slug: slug.to_string(),
            file: file.to_string(),
            target,
            labels: front
                .get("labels")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
            passing_score: front.get("passingScore").and_then(Value::as_f64).unwrap_or(1.0),
            sampling_rate: front.get("samplingRate").and_then(Value::as_f64).unwrap_or(100.0),
            rubric: rubric.to_string(),
            resolved: Resolved {
                worker: name,
                agent: Agent::Model(model),
                runner,
                secrets,
                mcp_servers,
                network_policy,
                required_repos: Vec::new(),
            },
            runner_spec,
            model_hosts: resolve::model_hosts(factory, resolve::DEFAULT_EXECUTOR),
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// The `scoreRun` request body.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScoreRequest {
    /// The visit to score, by its sequence number. Absent: score the finished run.
    #[serde(default)]
    pub visit: Option<i64>,
}

struct RunInfo {
    id: String,
    factory: String,
    intent: String,
    status: String,
    grounding: bool,
}

struct Scored {
    id: i64,
    seq: i64,
    scope: String,
    stage: String,
    worker: String,
    mode: String,
    outputs: Option<String>,
    artifacts: Value,
    diff: Option<String>,
}

/// Scores a stored visit, or the finished run. Returns whether anything new was stored, and the
/// `ScoreDecisions` view.
pub fn score_run(
    tx: &Transaction,
    env: &Env,
    run: &str,
    scorers: &[Scorer],
    req: &ScoreRequest,
    requested_by: &str,
) -> R<(bool, Value)> {
    let info = tx
        .query_row(
            "SELECT id, ifnull(factory_id, ''), intent, status,
                    json_extract(origin, '$.benchmark') IS NOT NULL AND json_extract(origin, '$.front.grounding') IS 1
             FROM runs WHERE id = ?1",
            [run],
            |r| {
                Ok(RunInfo {
                    id: r.get(0)?,
                    factory: r.get(1)?,
                    intent: r.get(2)?,
                    status: r.get(3)?,
                    grounding: r.get(4)?,
                })
            },
        )
        .optional()?
        .ok_or_else(|| EngineError::NotFound(format!("no run {run}")))?;
    if matches!(info.status.as_str(), "failed" | "cancelled") {
        return Err(EngineError::Conflict(format!(
            "the run is {}; its work is not scored",
            info.status
        )));
    }
    let visit = match req.visit {
        Some(seq) => {
            let v = tx
                .query_row(
                    "SELECT id, seq, scope_name, stage, worker, mode, outputs, artifacts, diff FROM stage_visits
                     WHERE run_id = ?1 AND seq = ?2",
                    params![info.id, seq],
                    |r| {
                        let artifacts: String = r.get(7)?;
                        Ok(Scored {
                            id: r.get(0)?,
                            seq: r.get(1)?,
                            scope: r.get(2)?,
                            stage: r.get(3)?,
                            worker: r.get(4)?,
                            mode: r.get(5)?,
                            outputs: r.get(6)?,
                            artifacts: serde_json::from_str(&artifacts).unwrap_or(json!([])),
                            diff: r.get(8)?,
                        })
                    },
                )
                .optional()?
                .ok_or_else(|| EngineError::NotFound(format!("run {} has no visit {seq}", info.id)))?;
            if v.outputs.is_none() || v.mode == "start" {
                return Err(EngineError::Conflict(format!(
                    "visit {seq} has no stored result to score"
                )));
            }
            Some(v)
        }
        None => {
            if info.status != "done" {
                return Err(EngineError::Conflict(format!(
                    "the run is {}; task scorers run once it is done",
                    info.status
                )));
            }
            None
        }
    };
    // A benchmark trial's run is also graded by Forge's correctness judge once it is done.
    let judge = match &visit {
        None => crate::bench::judge(tx, &info.id)?,
        Some(_) => None,
    };
    let chosen: Vec<&Scorer> = scorers
        .iter()
        .filter(|s| s.name != crate::bench::CORRECTNESS)
        .filter(|s| match (&s.target, &visit) {
            // A stage scorer grades visits of its stages, nested stages included.
            (Target::Stages(names), Some(v)) => v.mode != "solo" && names.contains(&v.stage),
            // A worker scorer grades the work that worker did; a nested stage's visit only
            // repeats the outputs of the visits inside it.
            (Target::Workers(names), Some(v)) => v.mode != "scope" && names.contains(&v.worker),
            (Target::Task, None) => true,
            _ => false,
        })
        .chain(judge.iter())
        .collect();

    let mut created = false;
    let mut decisions = Vec::new();
    for sc in chosen {
        let existing: Option<(bool, String, Option<String>)> = tx
            .query_row(
                "SELECT sampled, status, session_id FROM scorer_samples
                 WHERE run_id = ?1 AND ifnull(visit_id, 0) = ?2 AND scorer = ?3 AND superseded_at IS NULL",
                params![info.id, visit.as_ref().map(|v| v.id).unwrap_or(0), sc.name],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let (sampled, status, session) = match existing {
            Some(d) => d,
            None => {
                created = true;
                queue(tx, env, &info, visit.as_ref(), sc, requested_by)?
            }
        };
        let mut d = Map::new();
        d.insert("scorer".into(), Value::String(sc.name.clone()));
        d.insert("target".into(), Value::String(sc.target.name().into()));
        if let Some(v) = &visit {
            d.insert("visit".into(), Value::from(v.seq));
        }
        d.insert("samplingRate".into(), json!(sc.sampling_rate));
        d.insert("sampled".into(), Value::Bool(sampled));
        d.insert("status".into(), Value::String(status));
        runs::put(&mut d, "sessionId", session);
        decisions.push(Value::Object(d));
    }
    // Recorded even when no scorer applies, so the scorer client does not ask again.
    match &visit {
        Some(v) => tx.execute(
            "UPDATE stage_visits SET scored_at = ?2 WHERE id = ?1 AND scored_at IS NULL",
            params![v.id, env.now],
        )?,
        None => tx.execute(
            "UPDATE runs SET scored_at = ?2 WHERE id = ?1 AND scored_at IS NULL",
            params![info.id, env.now],
        )?,
    };
    let mut out = Map::new();
    out.insert("run".into(), Value::String(info.id.clone()));
    if let Some(v) = &visit {
        out.insert("visit".into(), Value::from(v.seq));
    }
    out.insert("decisions".into(), Value::Array(decisions));
    Ok((created, Value::Object(out)))
}

/// Marks the current decisions for a visit (by sequence number) or the task superseded, so the
/// next `score_run` decides again. A decision whose judge is still queued is refused (409).
pub fn supersede(tx: &Transaction, env: &Env, run: &str, visit: Option<i64>) -> R<usize> {
    let visit_id: i64 = match visit {
        Some(seq) => tx
            .query_row(
                "SELECT id FROM stage_visits WHERE run_id = ?1 AND seq = ?2",
                params![run, seq],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| EngineError::NotFound(format!("run {run} has no visit {seq}")))?,
        None => 0,
    };
    let queued: i64 = tx.query_row(
        "SELECT COUNT(*) FROM scorer_samples WHERE run_id = ?1 AND ifnull(visit_id, 0) = ?2
           AND superseded_at IS NULL AND status = 'queued'",
        params![run, visit_id],
        |r| r.get(0),
    )?;
    if queued > 0 {
        return Err(EngineError::Conflict(
            "a judge for this work is still queued; rescore once it has answered".into(),
        ));
    }
    let n = tx.execute(
        "UPDATE scorer_samples SET superseded_at = ?3 WHERE run_id = ?1 AND ifnull(visit_id, 0) = ?2
           AND superseded_at IS NULL",
        params![run, visit_id, env.now],
    )?;
    Ok(n)
}

/// Draws once for `sc`, stores the decision, and queues the judge when it is sampled.
fn queue(
    tx: &Transaction,
    env: &Env,
    run: &RunInfo,
    visit: Option<&Scored>,
    sc: &Scorer,
    requested_by: &str,
) -> R<(bool, String, Option<String>)> {
    let draw: f64 = rand::random();
    let sampled = sc.sampling_rate > 0.0 && draw * 100.0 < sc.sampling_rate;
    let sample = new_id("smp");
    tx.execute(
        "INSERT INTO scorer_samples (id, factory_id, run_id, visit_id, scorer, slug, target, sampling_rate, draw,
                                     sampled, labels, passing_score, status, requested_by, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 'skipped', ?13, ?14)",
        params![
            sample,
            run.factory,
            run.id,
            visit.map(|v| v.id),
            sc.name,
            sc.slug,
            sc.target.name(),
            sc.sampling_rate,
            draw,
            sampled,
            Value::Array(sc.labels.clone()).to_string(),
            sc.passing_score,
            requested_by,
            env.now
        ],
    )?;
    if !sampled {
        return Ok((false, "skipped".into(), None));
    }
    let session = new_id("ses");
    let (packet, secrets) = build_packet(tx, run, visit, sc, &session)?;
    let runner = packet.get("runner").and_then(Value::as_str).map(str::to_string);
    tx.execute(
        "INSERT INTO sessions (id, run_id, visit_id, kind, runner, status, packet, secrets, created_at, runner_spec,
                               factory_id)
         VALUES (?1, ?2, ?3, 'scorer', ?4, 'ready', ?5, ?6, ?7, ?8, ?9)",
        params![
            session,
            run.id,
            visit.map(|v| v.id),
            runner,
            packet.to_string(),
            json!(secrets).to_string(),
            env.now,
            sc.runner_spec.as_ref().map(Value::to_string),
            run.factory
        ],
    )?;
    tx.execute(
        "UPDATE scorer_samples SET status = 'queued', session_id = ?2 WHERE id = ?1",
        params![sample, session],
    )?;
    runs::touch(tx, &run.id, env.now)?;
    Ok((true, "queued".into(), Some(session)))
}

/// The end of the scored visit's stage session log, from its final attempt.
fn visit_log(tx: &Transaction, visit: i64) -> R<String> {
    let last: Option<(String, i64)> = tx
        .query_row(
            "SELECT id, attempt FROM sessions WHERE visit_id = ?1 AND kind = 'stage' AND status = 'finished'
             ORDER BY finished_at DESC, rowid DESC LIMIT 1",
            [visit],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((session, attempt)) = last else {
        return Ok(String::new());
    };
    let mut st = tx.prepare("SELECT chunk FROM session_logs WHERE session_id = ?1 AND attempt = ?2 ORDER BY seq")?;
    let chunks = st
        .query_map(params![session, attempt], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let log = chunks.concat();
    if log.len() <= MAX_LOG_BYTES {
        return Ok(log);
    }
    let mut start = log.len() - MAX_LOG_BYTES;
    while !log.is_char_boundary(start) {
        start += 1;
    }
    Ok(format!("…{}", &log[start..]))
}

/// Each visit's repository changes, oldest first, keeping the newest that fit in
/// [`runs::DIFF_CAP`] bytes together.
fn run_changes(tx: &Transaction, run: &str) -> R<Vec<Value>> {
    let mut st = tx.prepare(
        "SELECT seq, stage, worker, diff FROM stage_visits
         WHERE run_id = ?1 AND diff IS NOT NULL AND diff != '' ORDER BY seq DESC",
    )?;
    let rows = st.query_map([run], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
        ))
    })?;
    let mut out = Vec::new();
    let mut left = runs::DIFF_CAP;
    for row in rows {
        let (seq, stage, worker, diff) = row?;
        if diff.len() > left {
            break;
        }
        left -= diff.len();
        out.push(json!({ "visit": seq, "stage": stage, "worker": worker, "diff": diff }));
    }
    out.reverse();
    Ok(out)
}

fn build_packet(
    tx: &Transaction,
    run: &RunInfo,
    visit: Option<&Scored>,
    sc: &Scorer,
    session: &str,
) -> R<(Value, Vec<String>)> {
    let executors = runs::load_executors(tx, &run.factory)?;
    let template = executors.get(resolve::DEFAULT_EXECUTOR).ok_or_else(|| {
        let msg = format!(
            "scorer `{}` needs the `{}` executor, and none is set for this factory or the forge",
            sc.name,
            resolve::DEFAULT_EXECUTOR
        );
        EngineError::Unprocessable(msg.clone(), vec![diagnostic("executor-missing", &sc.file, "", msg)])
    })?;
    let r = &sc.resolved;
    let mut instructions = Map::new();
    instructions.insert("worker".into(), Value::String(packet::JUDGE_ROLE.into()));
    instructions.insert("rubric".into(), Value::String(sc.rubric.clone()));
    instructions.insert("labels".into(), Value::Array(sc.labels.clone()));
    instructions.insert("skills".into(), json!([]));
    instructions.insert("result".into(), Value::String(packet::scorer_contract(&sc.labels)));

    // The work to judge is data: it goes in the materials, never in the instructions.
    let mut materials = Map::new();
    materials.insert("intent".into(), Value::String(run.intent.clone()));
    match visit {
        Some(v) => {
            materials.insert("earlierOutputs".into(), json!([]));
            materials.insert(
                "stageResult".into(),
                json!({
                    "visit": v.seq,
                    "stage": v.stage,
                    "worker": v.worker,
                    "outputs": v.outputs.clone().unwrap_or_default(),
                    "artifacts": v.artifacts,
                }),
            );
            materials.insert("log".into(), Value::String(visit_log(tx, v.id)?));
            if let Some(d) = v.diff.as_deref().filter(|d| !d.is_empty()) {
                materials.insert(
                    "repositoryChanges".into(),
                    json!([{ "visit": v.seq, "stage": v.stage, "worker": v.worker, "diff": d }]),
                );
            }
        }
        None => {
            let all = runs::earlier(tx, &run.id, "", &[])?;
            let mut latest: Vec<Value> = Vec::new();
            for v in all {
                latest.retain(|x| x["stage"] != v["stage"]);
                latest.push(v);
            }
            materials.insert("earlierOutputs".into(), Value::Array(latest));
            let changes = run_changes(tx, &run.id)?;
            if !changes.is_empty() {
                materials.insert("repositoryChanges".into(), Value::Array(changes));
            }
        }
    }
    materials.insert("gateAnswers".into(), json!([]));

    let mut p = Map::new();
    p.insert("kind".into(), Value::String("scorer".into()));
    p.insert("run".into(), Value::String(run.id.clone()));
    p.insert("session".into(), Value::String(session.into()));
    p.insert(
        "scope".into(),
        Value::String(visit.map(|v| v.scope.clone()).unwrap_or_default()),
    );
    p.insert(
        "stage".into(),
        Value::String(visit.map(|v| v.stage.clone()).unwrap_or_default()),
    );
    p.insert(
        "worker".into(),
        Value::String(visit.map(|v| v.worker.clone()).unwrap_or_default()),
    );
    p.insert("visit".into(), Value::from(visit.map(|v| v.seq).unwrap_or(0)));
    p.insert(
        "mode".into(),
        Value::String(visit.map(|v| v.mode.clone()).unwrap_or_else(|| "task".into())),
    );
    p.insert("scorer".into(), Value::String(sc.name.clone()));
    p.insert("executor".into(), Value::String(r.executor().into()));
    p.insert("argv".into(), json!(resolve::argv(template, r)));
    p.insert("model".into(), Value::String(r.model().into()));
    if let Some(runner) = &r.runner {
        p.insert("runner".into(), Value::String(runner.clone()));
    }
    p.insert("secrets".into(), json!(r.secrets));
    p.insert("mcpServers".into(), Value::Object(r.mcp_servers.clone()));
    if let Some(np) = &r.network_policy {
        p.insert("networkPolicy".into(), np.clone());
    }
    if !sc.model_hosts.is_empty() {
        p.insert("modelHosts".into(), json!(sc.model_hosts));
    }
    p.insert("repositories".into(), json!([]));
    p.insert("instructions".into(), Value::Object(instructions));
    p.insert("materials".into(), Value::Object(materials));
    p.insert("edges".into(), json!([]));
    p.insert("gates".into(), json!([]));
    let mut secrets = r.secrets.clone();
    if run.grounding {
        crate::bench::isolate(&mut p, &mut secrets);
    }
    Ok((Value::Object(p), secrets))
}

/// Stores a judge's label. The inner error fails the attempt with that reason.
pub(crate) fn accept(tx: &Transaction, env: &Env, s: &SessionRow, raw: &Value) -> R<Result<(), String>> {
    let (sample, factory, scorer, labels, passing): (String, String, String, String, f64) = tx
        .query_row(
            "SELECT id, factory_id, scorer, labels, passing_score FROM scorer_samples WHERE session_id = ?1",
            [&s.id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?
        .ok_or_else(|| EngineError::Conflict(format!("session {} scores nothing", s.id)))?;
    let labels: Vec<Value> = serde_json::from_str(&labels).unwrap_or_default();
    let Some(label) = raw.get("label").and_then(Value::as_str) else {
        return Ok(Err(
            "result.json does not match the contract: it needs `label`, a string".into(),
        ));
    };
    let Some(score) = labels
        .iter()
        .find(|l| l["value"].as_str() == Some(label))
        .and_then(|l| l["score"].as_f64())
    else {
        let names: Vec<&str> = labels.iter().filter_map(|l| l["value"].as_str()).collect();
        return Ok(Err(format!(
            "label `{}` is not one of scorer `{scorer}`'s labels ({})",
            runs::truncate(label, 200),
            names.join(", ")
        )));
    };
    tx.execute(
        "INSERT INTO scores (id, factory_id, run_id, visit_id, sample_id, scorer, label, score, passing_score, passed,
                             session_id, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            new_id("scr"),
            factory,
            s.run_id,
            s.visit_id,
            sample,
            scorer,
            label,
            score,
            passing,
            score >= passing,
            s.id,
            env.now
        ],
    )?;
    tx.execute(
        "UPDATE scorer_samples SET status = 'scored', error = NULL WHERE id = ?1",
        [&sample],
    )?;
    if scorer == crate::bench::CORRECTNESS {
        tx.execute(
            "UPDATE benchmark_trials SET correctness = ?2 WHERE run_id = ?1",
            params![s.run_id, label],
        )?;
    }
    Ok(Ok(()))
}

/// Fails a judge's attempt. It retries up to the run's `maxAttemptsPerVisit`; then the score
/// fails. The run is never touched.
pub(crate) fn fail_attempt(tx: &Transaction, env: &Env, s: &SessionRow, reason: &str) -> R<Accepted> {
    let reason = runs::truncate(reason, 2000);
    let max: i64 = tx.query_row(
        "SELECT max_attempts_per_visit FROM runs WHERE id = ?1",
        [&s.run_id],
        |r| r.get(0),
    )?;
    let outcome = if s.attempt >= max {
        tx.execute(
            "UPDATE sessions SET status = 'failed', error = ?2, lease_id = NULL, lease_expires_at = NULL,
                                 finished_at = ?3 WHERE id = ?1",
            params![s.id, reason, env.now],
        )?;
        tx.execute(
            "UPDATE scorer_samples SET status = 'failed', error = ?2 WHERE session_id = ?1",
            params![s.id, reason],
        )?;
        "failed"
    } else {
        tx.execute(
            "UPDATE sessions SET status = 'ready', error = ?2, lease_id = NULL, lease_expires_at = NULL WHERE id = ?1",
            params![s.id, reason],
        )?;
        "retry"
    };
    Ok(Accepted {
        session_id: s.id.clone(),
        outcome: outcome.into(),
        detail: Some(reason),
        run_status: runs::run_status(tx, &s.run_id)?,
    })
}

/// Score views for `run_view`: `ScoreView`s by visit id, every `ScoreView` of the run, and every
/// scoring decision.
#[allow(clippy::type_complexity)]
pub(crate) fn views(conn: &rusqlite::Connection, run: &str) -> R<(HashMap<i64, Vec<Value>>, Vec<Value>, Vec<Value>)> {
    let mut by_visit: HashMap<i64, Vec<Value>> = HashMap::new();
    let mut all = Vec::new();
    {
        let mut st = conn.prepare(
            "SELECT sc.visit_id, v.seq, sc.scorer, sc.label, sc.score, sc.passing_score, sc.passed, sc.session_id,
                    sc.created_at, sm.superseded_at
             FROM scores sc LEFT JOIN stage_visits v ON v.id = sc.visit_id
             LEFT JOIN scorer_samples sm ON sm.id = sc.sample_id
             WHERE sc.run_id = ?1 ORDER BY sc.created_at, sc.rowid",
        )?;
        let rows = st.query_map([run], |r| {
            let mut m = Map::new();
            runs::put(&mut m, "visit", r.get::<_, Option<i64>>(1)?);
            m.insert("scorer".into(), Value::String(r.get(2)?));
            m.insert("label".into(), Value::String(r.get(3)?));
            m.insert("score".into(), json!(r.get::<_, f64>(4)?));
            m.insert("passingScore".into(), json!(r.get::<_, f64>(5)?));
            m.insert("passed".into(), Value::Bool(r.get(6)?));
            runs::put(&mut m, "sessionId", r.get::<_, Option<String>>(7)?);
            m.insert("createdAt".into(), Value::String(runs::time(r.get(8)?)));
            runs::put(&mut m, "supersededAt", runs::opt_time(r.get(9)?));
            Ok((r.get::<_, Option<i64>>(0)?, Value::Object(m)))
        })?;
        for row in rows {
            let (visit, v) = row?;
            if let Some(id) = visit {
                by_visit.entry(id).or_default().push(v.clone());
            }
            all.push(v);
        }
    }
    let mut st = conn.prepare(
        "SELECT sm.scorer, sm.target, v.seq, sm.sampling_rate, sm.sampled, sm.status, sm.session_id, sm.error,
                sm.created_at, sm.superseded_at
         FROM scorer_samples sm LEFT JOIN stage_visits v ON v.id = sm.visit_id
         WHERE sm.run_id = ?1 ORDER BY sm.created_at, sm.rowid",
    )?;
    let decisions = st
        .query_map([run], |r| {
            let mut m = Map::new();
            m.insert("scorer".into(), Value::String(r.get(0)?));
            m.insert("target".into(), Value::String(r.get(1)?));
            runs::put(&mut m, "visit", r.get::<_, Option<i64>>(2)?);
            m.insert("samplingRate".into(), json!(r.get::<_, f64>(3)?));
            m.insert("sampled".into(), Value::Bool(r.get(4)?));
            m.insert("status".into(), Value::String(r.get(5)?));
            runs::put(&mut m, "sessionId", r.get::<_, Option<String>>(6)?);
            runs::put(&mut m, "error", r.get::<_, Option<String>>(7)?);
            m.insert("createdAt".into(), Value::String(runs::time(r.get(8)?)));
            runs::put(&mut m, "supersededAt", runs::opt_time(r.get(9)?));
            Ok(Value::Object(m))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok((by_visit, all, decisions))
}

/// What the scorer client still has to ask `scoreRun` for: stored visits not yet scored, and
/// whether the run is `done` and not yet scored.
pub fn pending(conn: &rusqlite::Connection, run: &str) -> R<(String, Vec<i64>, bool)> {
    let (factory, status, scored): (String, String, Option<i64>) = conn.query_row(
        "SELECT ifnull(factory_id, ''), status, scored_at FROM runs WHERE id = ?1",
        [run],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    if matches!(status.as_str(), "failed" | "cancelled") {
        return Ok((factory, Vec::new(), false));
    }
    let mut st = conn.prepare(
        "SELECT seq FROM stage_visits WHERE run_id = ?1 AND outputs IS NOT NULL AND scored_at IS NULL
         AND mode != 'start' ORDER BY seq",
    )?;
    let visits = st.query_map([run], |r| r.get(0))?.collect::<Result<Vec<i64>, _>>()?;
    Ok((factory, visits, status == "done" && scored.is_none()))
}

/// Runs whose scoring the client has not finished: a stored visit not yet scored, or a `done`
/// run not yet scored. The server sweeps these every scheduler tick, so a restart between a
/// stored result and its scoring loses nothing.
pub fn pending_runs(conn: &rusqlite::Connection, limit: i64) -> R<Vec<String>> {
    let mut st = conn.prepare(
        "SELECT r.id FROM runs r WHERE r.status NOT IN ('failed', 'cancelled')
           AND ((r.status = 'done' AND r.scored_at IS NULL)
                OR EXISTS (SELECT 1 FROM stage_visits v WHERE v.run_id = r.id AND v.outputs IS NOT NULL
                           AND v.scored_at IS NULL AND v.mode != 'start'))
         ORDER BY r.scoring_blocked IS NOT NULL, r.updated_at LIMIT ?1",
    )?;
    let runs = st
        .query_map([limit], |r| r.get(0))?
        .collect::<Result<Vec<String>, _>>()?;
    Ok(runs)
}
