//! Benchmarks (phase 7): a trial replays one task of a suite in one configuration as a run.
//!
//! `createBenchmarkTrial` reads the suite and the task from the factory's tree, starts a run whose
//! intent is the task's `prompt`, and stores a `benchmark_trials` row that points at the run. The
//! run starts where the suite targets (a worker, a stage, or the whole task), the configuration
//! overrides `model` or `harness` for the workers it names, and each `startingRepoRefs` commit is
//! checked out in place of the default branch. When the run is `done`, Forge's correctness judge
//! grades it against the task's `successCriteria` and stores `pass` or `fail` on the trial.
//!
//! A trial records what it ran: the factory revision, the executor argv for each harness, and the
//! image for each runner (its digest once a runner reports it). `listBenchmarkTrials` groups the
//! suite's trials by task and configuration and says where a row's record differs, since two
//! trials compare only when those match apart from the configuration under test.

use crate::diagnostics::{Diagnostic, Severity};
use crate::resolve::{self, Agent, Resolved};
use crate::runs::{self, CreateRun, EngineError, Env, Origin, R, Trial, diagnostic, new_id};
use crate::score::{Scorer, Target};
use crate::validate::Checked;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// The scorer name of Forge's correctness judge in `scorer_samples` and `scores`.
pub const CORRECTNESS: &str = "forge:correctness";

/// The configuration name of a trial in a suite that declares no configurations.
pub const DEFAULT_CONFIGURATION: &str = "default";

fn model_api(key: &str) -> Option<&'static str> {
    match key {
        "ANTHROPIC_API_KEY" => Some("api.anthropic.com"),
        "OPENAI_API_KEY" => Some("api.openai.com"),
        "GEMINI_API_KEY" => Some("generativelanguage.googleapis.com"),
        _ => None,
    }
}

/// Apply the same constraints to every worker and judge of an opt-in grounding
/// trial. The runner receives no git credential, cloud identity or MCP config.
/// The normal runner network policy still applies to denied model hosts.
pub(crate) fn isolate(packet: &mut Map<String, Value>, secrets: &mut Vec<String>) {
    packet.insert("grounding".into(), json!(true));
    packet.remove("contribute");
    packet.remove("cloud");
    packet.insert("mcpServers".into(), json!({}));
    let mut policy = json!({"allowedHosts":[]});
    if let Some(denied) = packet.get("networkPolicy").and_then(|p| p.get("deniedHosts")) {
        policy["deniedHosts"] = denied.clone();
    }
    packet.insert("networkPolicy".into(), policy);
    if let Some(hosts) = packet.get_mut("modelHosts").and_then(Value::as_array_mut) {
        hosts.retain(|h| {
            matches!(
                h.as_str(),
                Some("api.anthropic.com" | "api.openai.com" | "generativelanguage.googleapis.com")
            )
        });
    }
    let auth = packet
        .get("harness")
        .and_then(|h| h.pointer("/auth/secretName"))
        .and_then(Value::as_str);
    let judge = packet.get("scorer").and_then(Value::as_str) == Some(CORRECTNESS);
    secrets.retain(|s| {
        (judge || Some(s.as_str()) == auth)
            && model_api(s).is_some_and(|host| {
                packet
                    .get("modelHosts")
                    .and_then(Value::as_array)
                    .is_some_and(|hosts| hosts.iter().any(|h| h == host))
            })
    });
    packet.insert("secrets".into(), json!(secrets));
}

/// The `createBenchmarkTrial` request body.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrialRequest {
    /// A task slug from the suite's `tasks`.
    pub task: String,
    /// A configuration name. Needed when the suite declares configurations.
    #[serde(default)]
    pub configuration: Option<String>,
}

/// A trial worked out from the factory's tree, before anything is stored.
#[derive(Debug, Clone)]
pub struct Plan {
    pub suite: String,
    pub suite_name: String,
    pub suite_file: String,
    pub task: String,
    pub configuration: String,
    /// The task's `prompt`, the run's intent.
    pub intent: String,
    /// Where the run starts: `{ "worker" }`, `{ "stage" }`, or `{}` for `scopeMode: task`.
    pub front: Value,
    pub overrides: BTreeMap<String, Value>,
    /// `{ codeForge, owner, name, ref }` for each `startingRepoRefs` entry.
    pub refs: Vec<Value>,
    /// The correctness judge, resolved now: model, runner, its runner file, MCP servers, network
    /// policy, and the task's success criteria.
    pub judge: Value,
    /// The configuration's `x-forge.factoryRef`: a git ref of the factory to run instead.
    pub factory_ref: Option<String>,
}

fn invalid(checked: &Checked) -> EngineError {
    let errors: Vec<Diagnostic> = checked
        .report
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .cloned()
        .collect();
    EngineError::Unprocessable(
        format!("the factory has {} error(s); run forge validate", errors.len()),
        errors,
    )
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
}

/// The code forge for a `startingRepoRefs` host: `x-forge.forgeHosts` in `factory.yaml`, then
/// the public hosts of GitHub, GitLab and Bitbucket.
fn forge_for_host(factory: &Value, host: &str) -> Option<String> {
    if let Some(f) = factory
        .pointer("/x-forge/forgeHosts")
        .and_then(|m| m.get(host))
        .and_then(Value::as_str)
    {
        return Some(f.to_string());
    }
    match host {
        "github.com" => Some("github".into()),
        "gitlab.com" => Some("gitlab".into()),
        "bitbucket.org" => Some("bitbucket".into()),
        _ => None,
    }
}

/// Reads the task's `startingRepoRefs` as `{ codeForge, owner, name, ref }`.
fn starting_refs(factory: &Value, task: &Value, file: &str) -> R<Vec<Value>> {
    let mut out = Vec::new();
    let mut bad = Vec::new();
    for (i, r) in task
        .get("startingRepoRefs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let pointer = format!("/startingRepoRefs/{i}");
        let parsed = match r {
            // `<host>:<owner>/<repo>@<sha>`; the owner may have several segments.
            Value::String(s) => (|| {
                let (host, rest) = s.split_once(':')?;
                let (path, sha) = rest.rsplit_once('@')?;
                let (owner, repo) = path.rsplit_once('/')?;
                Some((
                    Some(host.to_string()),
                    None,
                    owner.to_string(),
                    repo.to_string(),
                    sha.to_string(),
                ))
            })(),
            Value::Object(o) => (|| {
                Some((
                    None,
                    Some(o.get("codeForge")?.as_str()?.to_string()),
                    o.get("owner")?.as_str()?.to_string(),
                    o.get("repo")?.as_str()?.to_string(),
                    o.get("ref")?.as_str()?.to_string(),
                ))
            })(),
            _ => None,
        };
        let Some((host, forge, owner, name, sha)) = parsed else {
            bad.push(diagnostic(
                "starting-repo-ref",
                file,
                &pointer,
                "this entry is not `<host>:<owner>/<repo>@<sha>` or the structured form".into(),
            ));
            continue;
        };
        let forge = match (forge, host) {
            (Some(f), _) => f,
            (None, Some(h)) => match forge_for_host(factory, &h) {
                Some(f) => f,
                None => {
                    bad.push(diagnostic(
                        "starting-repo-host",
                        file,
                        &pointer,
                        format!("no code forge is known for host `{h}`; map it in factory.yaml x-forge.forgeHosts"),
                    ));
                    continue;
                }
            },
            (None, None) => unreachable!("one form or the other"),
        };
        out.push(json!({
            "codeForge": forge,
            "owner": owner,
            "name": name,
            "ref": sha.to_ascii_lowercase(),
        }));
    }
    if !bad.is_empty() {
        return Err(EngineError::Unprocessable(
            "the task's startingRepoRefs cannot be checked out".into(),
            bad,
        ));
    }
    Ok(out)
}

/// Works out a trial of `suite` (its directory slug) from a checked tree. The tree must validate,
/// as for `createRun`, so a suite whose task file is missing returns that diagnostic.
pub fn plan(checked: &Checked, suite: &str, req: &TrialRequest) -> R<Plan> {
    if !checked.report.valid {
        return Err(invalid(checked));
    }
    let tree = &checked.tree;
    let factory = tree.factory_value().cloned().unwrap_or(Value::Null);
    let su = tree
        .suites
        .iter()
        .find(|s| s.suite.id == suite)
        .ok_or_else(|| EngineError::NotFound(format!("no benchmark suite `{suite}`")))?;
    let doc = su.suite.data.as_ref().map(|d| d.value.clone()).unwrap_or(Value::Null);
    let file = su.suite.file.clone();
    let listed = doc
        .get("tasks")
        .and_then(Value::as_array)
        .is_some_and(|a| a.iter().any(|t| t.as_str() == Some(req.task.as_str())));
    let task = su
        .tasks
        .iter()
        .find(|t| t.id == req.task)
        .filter(|_| listed)
        .ok_or_else(|| EngineError::NotFound(format!("suite `{suite}` has no task `{}`", req.task)))?;
    let tdoc = task.data.as_ref().map(|d| d.value.clone()).unwrap_or(Value::Null);

    let configs: Vec<Value> = doc
        .get("configurations")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let (configuration, config) = match (&req.configuration, configs.is_empty()) {
        (None, true) => (DEFAULT_CONFIGURATION.to_string(), json!({})),
        (Some(n), true) if n == DEFAULT_CONFIGURATION => (n.clone(), json!({})),
        (None, false) => {
            return Err(EngineError::BadRequest(format!(
                "suite `{suite}` declares configurations; name one in `configuration`"
            )));
        }
        (Some(n), _) => match configs.iter().find(|c| c["name"].as_str() == Some(n.as_str())) {
            Some(c) => (n.clone(), c.clone()),
            None => {
                return Err(EngineError::NotFound(format!(
                    "suite `{suite}` has no configuration `{n}`"
                )));
            }
        },
    };

    let mut front = if let Some(w) = text(&doc, "worker") {
        json!({ "worker": w })
    } else if let Some(st) = text(&doc, "stage") {
        json!({ "stage": st })
    } else {
        json!({})
    };
    let mut overrides = BTreeMap::new();
    for o in config.get("workers").and_then(Value::as_array).into_iter().flatten() {
        let Some(w) = text(o, "worker") else { continue };
        let mut m = Map::new();
        if let Some(model) = o.get("model") {
            m.insert("model".into(), model.clone());
        }
        if let Some(h) = o.get("harness") {
            m.insert("harness".into(), h.clone());
        }
        overrides.insert(w, Value::Object(m));
    }
    let refs = starting_refs(&factory, &tdoc, &task.file)?;
    if let Some(option) = doc.pointer("/x-forge/grounding") {
        if !option.is_boolean() {
            return Err(EngineError::BadRequest("x-forge.grounding must be a boolean".into()));
        }
        if option == true {
            if refs.is_empty()
                || refs.iter().any(|r| {
                    let sha = r["ref"].as_str().unwrap_or_default();
                    !matches!(sha.len(), 40 | 64) || !sha.bytes().all(|b| b.is_ascii_hexdigit())
                })
            {
                return Err(EngineError::BadRequest(
                    "Grounding trials require full commit IDs in startingRepoRefs.".into(),
                ));
            }
            front["grounding"] = json!(true);
        }
    }

    let cs = doc.get("correctnessScorer").cloned().unwrap_or(json!({}));
    let defaults = factory.get("scorerDefaults").cloned().unwrap_or(json!({}));
    let model = text(&cs, "model").or_else(|| text(&defaults, "model")).ok_or_else(|| {
        let msg =
            "the correctness scorer has no model; set correctnessScorer.model in the suite or scorerDefaults.model"
                .to_string();
        EngineError::Unprocessable(
            msg.clone(),
            vec![diagnostic("correctness-model", &file, "/correctnessScorer", msg)],
        )
    })?;
    let runner = text(&cs, "runner").or_else(|| text(&defaults, "runner"));
    let runner_spec = runner.as_deref().and_then(|r| {
        tree.runners
            .iter()
            .find(|x| x.id == r)
            .and_then(|x| x.data.as_ref())
            .map(|d| d.value.clone())
    });
    let mut judge = json!({
        "model": model,
        "runner": runner,
        "runnerSpec": runner_spec,
        "mcpServers": defaults.get("mcpServers").filter(|v| v.is_object()).cloned().unwrap_or(json!({})),
        "networkPolicy": factory.get("networkPolicy").filter(|v| v.is_object()).cloned(),
        "modelHosts": crate::resolve::model_hosts(&factory, crate::resolve::DEFAULT_EXECUTOR),
        "criteria": text(&tdoc, "successCriteria").unwrap_or_default(),
        "file": file,
    });
    // The correctness judge has no harness auth. Only an explicitly declared
    // model key for its configured API can reach this opt-in judge.
    if front["grounding"] == true
        && let Some(allowed) = factory["secrets"].as_array()
        && let Some(names) = defaults["secrets"].as_array()
        && let Some(hosts) = judge["modelHosts"].as_array()
        && let Some(key) = names.iter().find(|name| {
            allowed.contains(name)
                && name
                    .as_str()
                    .and_then(model_api)
                    .is_some_and(|api| hosts.iter().any(|h| h == api))
        })
    {
        judge["modelSecret"] = key.clone();
    }
    Ok(Plan {
        suite: suite.to_string(),
        suite_name: text(&doc, "name").unwrap_or_else(|| suite.to_string()),
        suite_file: file,
        task: req.task.clone(),
        configuration,
        intent: text(&tdoc, "prompt").unwrap_or_default(),
        front,
        overrides,
        refs,
        judge,
        factory_ref: config
            .pointer("/x-forge/factoryRef")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string),
    })
}

/// Starts the trial's run on `checked` (the live tree, or the tree at the configuration's
/// `x-forge.factoryRef`) and stores the trial. `factory_commit` is the commit that ref resolved
/// to, when there is one. Returns the trial's view.
pub fn create(
    tx: &Transaction,
    env: &Env,
    factory: &str,
    checked: &Checked,
    plan: &Plan,
    factory_commit: Option<String>,
) -> R<Value> {
    let executors = runs::load_executors(tx, factory)?;
    let Some(judge_argv) = executors.get(resolve::DEFAULT_EXECUTOR).cloned() else {
        let msg = format!(
            "the correctness scorer runs on the `{}` executor, which has no executors row; set FORGE_EXECUTORS for forge serve",
            resolve::DEFAULT_EXECUTOR
        );
        return Err(EngineError::Unprocessable(
            msg.clone(),
            vec![diagnostic(
                "executor-missing",
                &plan.suite_file,
                "/correctnessScorer",
                msg,
            )],
        ));
    };
    let id = new_id("trl");
    let origin = Origin {
        kind: "benchmark".into(),
        front: plan.front.clone(),
        benchmark: Some(Trial {
            id: id.clone(),
            suite: plan.suite.clone(),
            task: plan.task.clone(),
            configuration: plan.configuration.clone(),
            overrides: plan.overrides.clone(),
            refs: plan.refs.clone(),
        }),
        ..Origin::default()
    };
    let request = CreateRun {
        intent: plan.intent.clone(),
        repositories: Vec::new(),
        automation: None,
        schedule: None,
    };
    let run = runs::create_run(tx, env, factory, checked, &request, Some(origin))?;
    if plan.front["grounding"] == true {
        // Fail before committing the run if the trial or its judge needs a
        // host runner. A host executor can inherit the operator's git login.
        let judge = plan.judge["runner"].as_str().unwrap_or(runs::HOST_RUNNER);
        if let Some(why) = runs::provider_refuses("docker", judge, plan.judge.get("runnerSpec")) {
            return Err(EngineError::Unprocessable(
                format!("Grounding judge needs Docker. {why}"),
                vec![],
            ));
        }
    }
    if let Some(c) = &factory_commit {
        // A tree checked out from a ref is not a git checkout itself; the snapshot keeps its commit.
        tx.execute(
            "UPDATE factory_snapshots SET git_commit = ?2
             WHERE id = (SELECT snapshot_id FROM runs WHERE id = ?1) AND git_commit IS NULL",
            params![run, c],
        )?;
    }
    let (hash, commit, mut execs, mut runners) = runs::run_record(tx, &run)?;
    // The judge's harness and runner are part of what the trial ran.
    execs.insert(resolve::DEFAULT_EXECUTOR.to_string(), judge_argv);
    let judge_runner = plan.judge["runner"].as_str().unwrap_or(runs::HOST_RUNNER).to_string();
    runners
        .entry(judge_runner)
        .or_insert_with(|| runs::runner_image(Some(&plan.judge["runnerSpec"])));
    tx.execute(
        "INSERT INTO benchmark_trials (id, factory_id, suite, suite_name, task, configuration, run_id, starting_refs,
                                       factory_commit, snapshot_hash, factory_ref, executors, runners, judge,
                                       created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            id,
            factory,
            plan.suite,
            plan.suite_name,
            plan.task,
            plan.configuration,
            run,
            Value::Array(plan.refs.clone()).to_string(),
            factory_commit.or(commit),
            hash,
            plan.factory_ref,
            json!(execs).to_string(),
            json!(runners).to_string(),
            plan.judge.to_string(),
            env.now
        ],
    )?;
    view(tx, &id, env.now)
}

/// Forge's correctness judge for `run`, when the run is a trial. It grades the finished run
/// against the task's `successCriteria` with `pass` (score 1) or `fail` (score 0).
pub(crate) fn judge(conn: &Connection, run: &str) -> R<Option<Scorer>> {
    let Some(raw): Option<String> = conn
        .query_row("SELECT judge FROM benchmark_trials WHERE run_id = ?1", [run], |r| {
            r.get(0)
        })
        .optional()?
    else {
        return Ok(None);
    };
    let j: Value = serde_json::from_str(&raw).unwrap_or(json!({}));
    let criteria = j["criteria"].as_str().unwrap_or_default();
    Ok(Some(Scorer {
        name: CORRECTNESS.into(),
        slug: CORRECTNESS.into(),
        file: j["file"].as_str().unwrap_or_default().to_string(),
        target: Target::Task,
        labels: vec![
            json!({ "value": "pass", "score": 1, "description": "The work meets every success criterion." }),
            json!({ "value": "fail", "score": 0, "description": "The work misses a criterion, or the evidence does not show that it meets it." }),
        ],
        passing_score: 1.0,
        sampling_rate: 100.0,
        rubric: format!(
            "Decide whether this run did what its benchmark task asked, judged only by the task's success criteria.\n\n\
             Success criteria:\n\n{criteria}\n\n\
             The materials hold the stages' outputs and, when the runner sent them, the repository changes each \
             session committed. Judge the work by those changes where they are shown, not only by what the stages say \
             they did.\n\n\
             Choose `pass` when the work meets every criterion. Choose `fail` when it misses any of them, or when the \
             materials do not show that it meets them."
        ),
        resolved: Resolved {
            worker: CORRECTNESS.into(),
            agent: Agent::Model(j["model"].as_str().unwrap_or_default().to_string()),
            runner: j["runner"].as_str().map(str::to_string),
            secrets: j["modelSecret"].as_str().map(str::to_owned).into_iter().collect(),
            mcp_servers: j["mcpServers"].as_object().cloned().unwrap_or_default(),
            network_policy: j.get("networkPolicy").filter(|v| v.is_object()).cloned(),
            required_repos: Vec::new(),
        },
        runner_spec: j.get("runnerSpec").filter(|v| v.is_object()).cloned(),
        model_hosts: j["modelHosts"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default(),
    }))
}

fn parse(s: &str) -> Value {
    serde_json::from_str(s).unwrap_or(Value::Null)
}

/// The `BenchmarkTrial` view.
pub fn view(conn: &Connection, id: &str, now: i64) -> R<Value> {
    #[allow(clippy::type_complexity)]
    let row: Option<(
        Vec<String>,
        String,
        Option<String>,
        String,
        Option<String>,
        [String; 3],
        Option<String>,
        i64,
        (String, i64, i64, Option<i64>),
    )> = conn
        .query_row(
            "SELECT t.factory_id, t.suite, t.suite_name, t.task, t.configuration, t.run_id, t.starting_refs,
                    t.factory_commit, t.snapshot_hash, t.factory_ref, t.executors, t.runners, t.correctness,
                    t.created_at, r.status, r.stage_visits, r.created_at, r.finished_at
             FROM benchmark_trials t JOIN runs r ON r.id = t.run_id WHERE t.id = ?1",
            [id],
            |r| {
                Ok((
                    vec![r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?],
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                    [r.get(10)?, r.get(11)?, String::new()],
                    r.get(12)?,
                    r.get(13)?,
                    (r.get(14)?, r.get(15)?, r.get(16)?, r.get(17)?),
                ))
            },
        )
        .optional()?;
    let Some((f, refs, commit, hash, factory_ref, [execs, runners, _], correctness, created, run)) = row else {
        return Err(EngineError::NotFound(format!("no benchmark trial {id}")));
    };
    let (status, visits, run_created, finished) = run;
    let run_id = f[5].clone();

    // The digest each runner reported for this run's sessions.
    let mut runners = parse(&runners);
    {
        let mut st = conn.prepare(
            "SELECT ifnull(runner, ?2), placement FROM sessions WHERE run_id = ?1 AND placement IS NOT NULL
             ORDER BY created_at, rowid",
        )?;
        let rows = st.query_map(params![run_id, runs::HOST_RUNNER], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (name, placement) = row?;
            if let Some(d) = parse(&placement).get("imageDigest").and_then(Value::as_str)
                && let Some(m) = runners.as_object_mut()
            {
                let e = m.entry(name).or_insert_with(|| json!({}));
                e["digest"] = json!(d);
            }
        }
    }

    let mut judge = Map::new();
    let sample: Option<(String, Option<String>)> = conn
        .query_row(
            "SELECT status, error FROM scorer_samples WHERE run_id = ?1 AND scorer = ?2 AND superseded_at IS NULL",
            params![run_id, CORRECTNESS],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let judge_status = match (&sample, status.as_str()) {
        (Some((s, _)), _) => s.clone(),
        (None, "failed" | "cancelled") => "none".into(),
        (None, _) => "waiting".into(),
    };
    judge.insert("status".into(), json!(judge_status));
    runs::put(&mut judge, "result", correctness);
    runs::put(&mut judge, "error", sample.and_then(|(_, e)| e));

    let mut st = conn.prepare(
        "SELECT sc.scorer, sc.label, sc.score, sc.passed, v.seq FROM scores sc
         LEFT JOIN stage_visits v ON v.id = sc.visit_id
         WHERE sc.run_id = ?1 AND sc.scorer != ?2 ORDER BY sc.created_at, sc.rowid",
    )?;
    let scores = st
        .query_map(params![run_id, CORRECTNESS], |r| {
            let mut m = Map::new();
            m.insert("scorer".into(), Value::String(r.get(0)?));
            m.insert("label".into(), Value::String(r.get(1)?));
            m.insert("score".into(), json!(r.get::<_, f64>(2)?));
            m.insert("passed".into(), Value::Bool(r.get(3)?));
            runs::put(&mut m, "visit", r.get::<_, Option<i64>>(4)?);
            Ok(Value::Object(m))
        })?
        .collect::<Result<Vec<_>, _>>()?;

    let mut record = Map::new();
    runs::put(&mut record, "factoryCommit", commit);
    record.insert("snapshot".into(), json!(hash));
    runs::put(&mut record, "factoryRef", factory_ref);
    record.insert("executors".into(), parse(&execs));
    record.insert("runners".into(), runners);

    let mut m = Map::new();
    m.insert("id".into(), json!(id));
    m.insert("factory".into(), json!(f[0]));
    m.insert("suite".into(), json!(f[1]));
    m.insert("suiteName".into(), json!(f[2]));
    m.insert("task".into(), json!(f[3]));
    m.insert("configuration".into(), json!(f[4]));
    m.insert("run".into(), json!(run_id));
    m.insert("runStatus".into(), json!(status));
    m.insert("stageVisits".into(), json!(visits));
    m.insert(
        "wallClockSeconds".into(),
        json!((finished.unwrap_or(now) - run_created).max(0) / 1000),
    );
    m.insert("startingRepoRefs".into(), parse(&refs));
    m.insert("record".into(), Value::Object(record));
    m.insert("correctness".into(), Value::Object(judge));
    m.insert("scores".into(), Value::Array(scores));
    m.insert("createdAt".into(), json!(runs::time(created)));
    runs::put(&mut m, "finishedAt", runs::opt_time(finished));
    Ok(Value::Object(m))
}

/// Where two trials' records differ, apart from the configuration under test: a configuration
/// with `x-forge.factoryRef` runs another revision on purpose, a harness or runner that only one
/// trial uses is the configuration's choice, and a runner's image is compared by digest when
/// both runners reported one.
pub fn differences(a: &Value, b: &Value) -> Vec<String> {
    let mut out = Vec::new();
    if a["startingRepoRefs"] != b["startingRepoRefs"] {
        out.push("starting commits".to_string());
    }
    let (ra, rb) = (&a["record"], &b["record"]);
    if ra.get("factoryRef").is_none() && rb.get("factoryRef").is_none() && ra["snapshot"] != rb["snapshot"] {
        out.push("factory revision".to_string());
    }
    if let (Some(ea), Some(eb)) = (ra["executors"].as_object(), rb["executors"].as_object()) {
        for (h, argv) in ea {
            if eb.get(h).is_some_and(|x| x != argv) {
                out.push(format!("executor argv for {h}"));
            }
        }
    }
    if let (Some(ia), Some(ib)) = (ra["runners"].as_object(), rb["runners"].as_object()) {
        for (r, x) in ia {
            let Some(y) = ib.get(r) else { continue };
            let differs = match (x.get("digest"), y.get("digest")) {
                (Some(d1), Some(d2)) => d1 != d2,
                _ => x.get("image") != y.get("image"),
            };
            if differs {
                out.push(format!("image for runner {r}"));
            }
        }
    }
    out
}

/// The `BenchmarkComparison` view of `suite` in `factory`: for each task, one row per
/// configuration with its latest trial, and what in that trial's record differs from the
/// record most of the task's rows share (the earliest row's, on a tie).
/// A configuration's latest trial and how many it has.
type Latest = (String, Value, usize);

pub fn list(conn: &Connection, factory: &str, suite: &str, now: i64) -> R<Value> {
    let ids: Vec<String> = {
        let mut st = conn.prepare(
            "SELECT id FROM benchmark_trials WHERE factory_id = ?1 AND suite = ?2 ORDER BY created_at, rowid",
        )?;
        st.query_map(params![factory, suite], |r| r.get(0))?
            .collect::<Result<_, _>>()?
    };
    let trials = ids.iter().map(|id| view(conn, id, now)).collect::<R<Vec<Value>>>()?;

    // task -> configuration -> (latest trial, count), in order of first appearance.
    let mut tasks: Vec<(String, Vec<Latest>)> = Vec::new();
    for t in &trials {
        let task = t["task"].as_str().unwrap_or_default().to_string();
        let conf = t["configuration"].as_str().unwrap_or_default().to_string();
        let i = match tasks.iter().position(|(k, _)| *k == task) {
            Some(i) => i,
            None => {
                tasks.push((task, Vec::new()));
                tasks.len() - 1
            }
        };
        let rows = &mut tasks[i].1;
        match rows.iter_mut().find(|(c, _, _)| *c == conf) {
            Some(r) => {
                r.1 = t.clone();
                r.2 += 1;
            }
            None => rows.push((conf, t.clone(), 1)),
        }
    }
    let mut out_tasks = Vec::new();
    for (task, rows) in tasks {
        // The reference row: the one whose record matches the most rows; the earliest on a tie.
        let agree = |i: usize| rows.iter().filter(|r| differences(&rows[i].1, &r.1).is_empty()).count();
        let mut reference = 0;
        let mut best = 0;
        for (i, (_, t, _)) in rows.iter().enumerate() {
            let n = agree(i);
            let earlier = t["createdAt"].as_str() < rows[reference].1["createdAt"].as_str();
            if n > best || (n == best && earlier) {
                best = n;
                reference = i;
            }
        }
        let out_rows: Vec<Value> = rows
            .iter()
            .map(|(conf, t, n)| {
                let d = differences(t, &rows[reference].1);
                json!({
                    "configuration": conf,
                    "trials": n,
                    "comparable": d.is_empty(),
                    "differs": d,
                    "trial": t,
                })
            })
            .collect();
        out_tasks.push(json!({ "task": task, "rows": out_rows }));
    }
    let name = trials
        .last()
        .and_then(|t| t["suiteName"].as_str())
        .unwrap_or(suite)
        .to_string();
    let mut newest = trials;
    newest.reverse();
    newest.truncate(200);
    Ok(json!({
        "factory": factory,
        "suite": suite,
        "name": name,
        "tasks": out_tasks,
        "trials": newest,
    }))
}
