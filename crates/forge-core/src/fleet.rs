//! Fleet status (phase 11): each factory's health, counts, and what needs a person.
//!
//! Status is computed when asked, from existing tables, the factory's tree and git status, and
//! the server's environment. Nothing here is stored. `forge serve` caches each factory's status
//! for five seconds, so a console open in many tabs does not multiply the work.

use crate::db::FactoryRow;
use crate::diagnostics::Severity;
use crate::loader::Tree;
use crate::runs::{self, EngineError};
use crate::validate::Checked;
use rusqlite::{Transaction, params};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

type R<T> = Result<T, EngineError>;

/// The keys of `x-forge.status`.
pub const THRESHOLD_KEYS: [&str; 3] = ["gateMinutes", "readyMinutes", "failureHours"];

/// A machine counts as online when it called within this long.
pub const ONLINE_MS: i64 = 2 * 60 * 1000;

const HOUR: i64 = 3600 * 1000;
const DAY: i64 = 24 * HOUR;

/// When a factory needs attention: a gate waiting, a session ready and unclaimed, a run failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Thresholds {
    pub gate_minutes: i64,
    pub ready_minutes: i64,
    pub failure_hours: i64,
}

impl Default for Thresholds {
    fn default() -> Thresholds {
        Thresholds {
            gate_minutes: 60,
            ready_minutes: 10,
            failure_hours: 24,
        }
    }
}

impl Thresholds {
    /// The defaults, with what `x-forge.status` in `factory.yaml` sets.
    pub fn of(factory: Option<&Value>) -> Thresholds {
        let mut t = Thresholds::default();
        let get = |k: &str| {
            factory
                .and_then(|f| f.pointer(&format!("/x-forge/status/{k}")))
                .and_then(Value::as_i64)
                .filter(|n| *n > 0)
        };
        if let Some(n) = get("gateMinutes") {
            t.gate_minutes = n;
        }
        if let Some(n) = get("readyMinutes") {
            t.ready_minutes = n;
        }
        if let Some(n) = get("failureHours") {
            t.failure_hours = n;
        }
        t
    }

    fn json(&self) -> Value {
        json!({
            "gateMinutes": self.gate_minutes,
            "readyMinutes": self.ready_minutes,
            "failureHours": self.failure_hours,
        })
    }
}

// ---- secrets ------------------------------------------------------------------------------------

/// One place a factory file names a secret.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SecretPlace {
    pub name: String,
    pub file: String,
    pub pointer: String,
    /// `allowlist`, `secrets`, `harness`, `mcp`, `runSecrets`, `registry`, `webhook` or
    /// `provider`.
    pub kind: &'static str,
}

/// Whether a secret of this kind is sent to sessions, and so must be in the root allowlist.
/// Webhook and provider secrets are read by the server only.
pub fn sent_to_sessions(kind: &str) -> bool {
    !matches!(kind, "webhook" | "provider" | "allowlist")
}

fn push(out: &mut Vec<SecretPlace>, name: &str, file: &str, pointer: String, kind: &'static str) {
    if !name.trim().is_empty() {
        out.push(SecretPlace {
            name: name.to_string(),
            file: file.to_string(),
            pointer,
            kind,
        });
    }
}

fn list_at(out: &mut Vec<SecretPlace>, v: &Value, file: &str, pointer: &str, kind: &'static str) {
    if let Some(list) = v.pointer(pointer).and_then(Value::as_array) {
        for (i, n) in list.iter().enumerate() {
            if let Some(n) = n.as_str() {
                push(out, n, file, format!("{pointer}/{i}"), kind);
            }
        }
    }
}

fn harness_at(out: &mut Vec<SecretPlace>, v: &Value, file: &str, harness: &str) {
    let p = format!("{harness}/auth/secretName");
    if let Some(n) = v.pointer(&p).and_then(Value::as_str) {
        push(out, n, file, p, "harness");
    }
}

fn mcp_at(out: &mut Vec<SecretPlace>, v: &Value, file: &str, pointer: &str) {
    let Some(servers) = v.pointer(pointer).and_then(Value::as_object) else {
        return;
    };
    for (server, entry) in servers {
        for part in ["headers", "env"] {
            for (key, val) in entry.get(part).and_then(Value::as_object).into_iter().flatten() {
                for n in crate::validate::secret_refs(val.as_str().unwrap_or("")) {
                    let p = format!(
                        "{pointer}/{}/{part}/{}",
                        crate::yaml::escape_pointer(server),
                        crate::yaml::escape_pointer(key)
                    );
                    push(out, &n, file, p, "mcp");
                }
            }
        }
    }
}

/// Every place the factory's files name a secret, in the order of the files.
pub fn secret_places(tree: &Tree) -> Vec<SecretPlace> {
    let mut out = Vec::new();
    let factory = "factory.yaml";
    if let Some(f) = tree.factory_value() {
        list_at(&mut out, f, factory, "/secrets", "allowlist");
        for base in ["/workerDefaults", "/scorerDefaults"] {
            list_at(&mut out, f, factory, &format!("{base}/secrets"), "secrets");
            harness_at(&mut out, f, factory, &format!("{base}/harness"));
            mcp_at(&mut out, f, factory, &format!("{base}/mcpServers"));
        }
        for (p, entry) in f
            .pointer("/x-forge/providers")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
        {
            if let Some(n) = entry.get("secretName").and_then(Value::as_str) {
                push(
                    &mut out,
                    n,
                    factory,
                    format!("/x-forge/providers/{}/secretName", crate::yaml::escape_pointer(p)),
                    "provider",
                );
            }
        }
    }
    let markdown = tree
        .workers
        .iter()
        .chain(tree.automations.iter())
        .chain(tree.scorers.iter());
    for m in markdown {
        let Some(d) = &m.data else { continue };
        let v = &d.front.value;
        list_at(&mut out, v, &m.file, "/secrets", "secrets");
        harness_at(&mut out, v, &m.file, "/harness");
        mcp_at(&mut out, v, &m.file, "/mcpServers");
        list_at(&mut out, v, &m.file, "/x-forge/runSecrets", "runSecrets");
    }
    for su in &tree.suites {
        let Some(d) = &su.suite.data else { continue };
        let v = &d.value;
        list_at(&mut out, v, &su.suite.file, "/correctnessScorer/secrets", "secrets");
        harness_at(&mut out, v, &su.suite.file, "/correctnessScorer/harness");
        for (i, c) in v
            .get("configurations")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .enumerate()
        {
            for (j, _) in c
                .get("workers")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .enumerate()
            {
                harness_at(
                    &mut out,
                    v,
                    &su.suite.file,
                    &format!("/configurations/{i}/workers/{j}/harness"),
                );
            }
        }
    }
    for r in &tree.runners {
        let Some(d) = &r.data else { continue };
        let p = "/platform/linux/registryCredentialSecretName";
        if let Some(n) = d.value.pointer(p).and_then(Value::as_str) {
            push(&mut out, n, &r.file, p.to_string(), "registry");
        }
    }
    for w in &tree.webhooks {
        let Some(d) = &w.data else { continue };
        if let Some(n) = d.value.get("secretName").and_then(Value::as_str) {
            push(&mut out, n, &w.file, "/secretName".into(), "webhook");
        }
    }
    out
}

/// The `FactorySecrets` view: each name, where it is named, whether it is allowlisted and set.
/// Values are never read into the view; `set` only says whether the server's environment has one.
pub fn secrets_view(tree: &Tree, is_set: &dyn Fn(&str) -> bool) -> Value {
    let places = secret_places(tree);
    let allow: BTreeSet<&str> = places
        .iter()
        .filter(|p| p.kind == "allowlist")
        .map(|p| p.name.as_str())
        .collect();
    let mut by_name: BTreeMap<&str, Vec<&SecretPlace>> = BTreeMap::new();
    for p in &places {
        by_name.entry(p.name.as_str()).or_default().push(p);
    }
    let mut out = Vec::new();
    for (name, ps) in by_name {
        let allowlisted = allow.contains(name);
        let set = is_set(name);
        let needs_allow = ps.iter().any(|p| sent_to_sessions(p.kind));
        let mut problems = Vec::new();
        if needs_allow && !allowlisted {
            problems.push("not in factory.yaml secrets, so Forge will not send it to sessions");
        }
        if !set {
            problems.push("not set in forge serve's environment");
        }
        out.push(json!({
            "name": name,
            "allowlisted": allowlisted,
            "set": set,
            "places": ps.iter().map(|p| json!({ "file": p.file, "pointer": p.pointer, "kind": p.kind })).collect::<Vec<_>>(),
            "problems": problems,
        }));
    }
    json!({ "secrets": out })
}

// ---- refused deliveries -------------------------------------------------------------------------

/// A delivery the server refused before storing it, such as for a bad signature. The server keeps
/// the most recent ones in memory, so the fleet can show them.
#[derive(Debug, Clone)]
pub struct Refusal {
    pub factory: String,
    /// `webhook` or `provider`.
    pub source_kind: &'static str,
    pub source: String,
    /// `credential` (the signature or token was wrong) or `setup` (the factory cannot check it).
    pub reason: &'static str,
    pub at: i64,
}

/// How many refusals the server keeps.
pub const REFUSALS_KEPT: usize = 200;

// ---- status -------------------------------------------------------------------------------------

/// What the database part of a status needs from outside it.
pub struct Inputs<'a> {
    pub row: &'a FactoryRow,
    /// The validated tree, or `None` when validation could not run.
    pub checked: Option<&'a Checked>,
    pub git: Option<&'a Value>,
    pub refusals: &'a [Refusal],
    pub is_set: &'a dyn Fn(&str) -> bool,
    pub now: i64,
}

/// A reason for a health other than `healthy`.
fn reason(level: &str, code: &str, message: impl Into<String>) -> Value {
    json!({ "level": level, "code": code, "message": message.into() })
}

/// A "needs a person" item.
fn need(kind: &str, factory: &str, at: i64, title: impl Into<String>, extra: Value) -> Value {
    let mut v = json!({
        "kind": kind,
        "factory": factory,
        "at": runs::time(at),
        "title": title.into(),
    });
    if let (Some(m), Value::Object(e)) = (v.as_object_mut(), extra) {
        m.extend(e);
    }
    v
}

fn count(tx: &Transaction, sql: &str, p: impl rusqlite::Params) -> R<i64> {
    Ok(tx.query_row(sql, p, |r| r.get(0))?)
}

/// The workers the blueprint's stages and scopes use.
fn stage_workers(c: &Checked) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if let Some(bp) = &c.blueprint {
        out.insert(bp.worker.clone());
        for s in &bp.stages {
            out.insert(s.worker.clone());
        }
        for s in &bp.scopes {
            out.insert(s.worker.clone());
        }
    }
    out
}

/// The runner names the blueprint's stages resolve to, with a worker that uses each.
fn stage_runners(c: &Checked) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Some(factory) = c.tree.factory_value() else {
        return out;
    };
    for w in stage_workers(c) {
        let Some(front) = c
            .tree
            .worker(&w)
            .and_then(|m| m.data.as_ref())
            .map(|m| m.front.value.clone())
        else {
            continue;
        };
        if let Ok(r) = crate::resolve::resolve(factory, &w, &front) {
            let name = r.runner.unwrap_or_else(|| runs::HOST_RUNNER.to_string());
            out.entry(name).or_insert(w);
        }
    }
    out
}

/// One factory's status and its "needs a person" items.
pub fn status(tx: &Transaction, i: &Inputs) -> R<(Value, Vec<Value>)> {
    let f = &i.row.id;
    let now = i.now;
    let th = Thresholds::of(i.checked.and_then(|c| c.tree.factory_value()));
    let mut broken: Vec<Value> = Vec::new();
    let mut attention: Vec<Value> = Vec::new();
    let mut needs: Vec<Value> = Vec::new();

    // Runs.
    let running = count(
        tx,
        "SELECT COUNT(*) FROM runs WHERE factory_id = ?1 AND status = 'running'",
        [f],
    )?;
    let gated = count(
        tx,
        "SELECT COUNT(*) FROM runs WHERE factory_id = ?1 AND status = 'gated'",
        [f],
    )?;
    let failed_24h = count(
        tx,
        "SELECT COUNT(*) FROM runs WHERE factory_id = ?1 AND status = 'failed' AND updated_at >= ?2",
        params![f, now - DAY],
    )?;
    let done_24h = count(
        tx,
        "SELECT COUNT(*) FROM runs WHERE factory_id = ?1 AND status = 'done' AND updated_at >= ?2",
        params![f, now - DAY],
    )?;
    {
        let mut st = tx.prepare(
            "SELECT id, intent, ifnull(reason, ''), updated_at FROM runs
             WHERE factory_id = ?1 AND status = 'failed' AND updated_at >= ?2 ORDER BY updated_at DESC LIMIT 20",
        )?;
        let rows = st.query_map(params![f, now - th.failure_hours * HOUR], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
            ))
        })?;
        let mut n = 0;
        for row in rows {
            let (id, intent, why, at) = row?;
            n += 1;
            let title = format!("Run {id} failed: {}", if why.is_empty() { intent } else { why });
            needs.push(need("failed-run", f, at, title, json!({ "run": id })));
        }
        if n > 0 {
            attention.push(reason(
                "attention",
                "run-failed",
                format!("{n} run(s) failed in the last {} hour(s)", th.failure_hours),
            ));
        }
    }

    // Gates.
    let mut oldest_gate: Option<i64> = None;
    let mut open_gates = 0;
    {
        let mut st = tx.prepare(
            "SELECT r.id, v.stage, g.name, g.opened_at FROM gates g
             JOIN stage_visits v ON v.id = g.visit_id JOIN runs r ON r.id = v.run_id
             WHERE r.factory_id = ?1 AND r.status = 'gated' AND v.status = 'gated' AND g.answer IS NULL
             ORDER BY g.opened_at",
        )?;
        let rows = st.query_map([f], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
            ))
        })?;
        for row in rows {
            let (run, stage, gate, at) = row?;
            open_gates += 1;
            oldest_gate.get_or_insert(at);
            needs.push(need(
                "gate",
                f,
                at,
                format!("Gate {gate} on stage {stage} of run {run} waits for an answer"),
                json!({ "run": run, "gate": gate, "stage": stage }),
            ));
        }
    }
    if let Some(at) = oldest_gate
        && now - at > th.gate_minutes * 60_000
    {
        attention.push(reason(
            "attention",
            "gate-waiting",
            format!("a gate has waited more than {} minute(s)", th.gate_minutes),
        ));
    }

    // The queue: sessions ready and not claimed.
    let (ready, oldest_ready): (i64, Option<i64>) = tx.query_row(
        "SELECT COUNT(*), MIN(s.created_at) FROM sessions s JOIN runs r ON r.id = s.run_id
         WHERE s.factory_id = ?1 AND s.status = 'ready'
           AND (r.status = 'running' OR (s.kind = 'scorer' AND r.status IN ('gated', 'done')))",
        [f],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if let Some(at) = oldest_ready
        && now - at > th.ready_minutes * 60_000
    {
        attention.push(reason(
            "attention",
            "session-waiting",
            format!("a session has been ready for more than {} minute(s)", th.ready_minutes),
        ));
    }

    // Runners: endpoints and the machines online for them.
    let endpoints: Vec<String> = {
        let mut st = tx.prepare("SELECT name FROM runner_endpoints WHERE factory_id = ?1 ORDER BY name")?;
        st.query_map([f], |r| r.get(0))?.collect::<Result<_, _>>()?
    };
    let mut served: BTreeSet<String> = BTreeSet::new();
    let mut machines_online = 0;
    {
        let mut st = tx.prepare("SELECT names, last_seen_at FROM runner_machines")?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
        for row in rows {
            let (names, seen) = row?;
            let mine: Vec<String> = crate::api_runs::machine_endpoints(&names)
                .into_iter()
                .filter(|(mf, _)| mf == f)
                .map(|(_, n)| n)
                .collect();
            if mine.is_empty() || now - seen > ONLINE_MS {
                continue;
            }
            machines_online += 1;
            served.extend(mine);
        }
    }
    let unserved: Vec<&String> = endpoints.iter().filter(|e| !served.contains(*e)).collect();
    {
        let mut st = tx.prepare(
            "SELECT COALESCE(s.runner, 'host'), COUNT(*), MIN(s.created_at) FROM sessions s JOIN runs r ON r.id = s.run_id
             WHERE s.factory_id = ?1 AND s.status = 'ready'
               AND (r.status = 'running' OR (s.kind = 'scorer' AND r.status IN ('gated', 'done')))
             GROUP BY COALESCE(s.runner, 'host')",
        )?;
        let rows = st.query_map([f], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))
        })?;
        for row in rows {
            let (name, n, at) = row?;
            if !served.contains(&name) {
                needs.push(need(
                    "unserved-endpoint",
                    f,
                    at,
                    format!("{n} session(s) wait for runner {name}, and no machine serves it"),
                    json!({ "endpoint": name }),
                ));
            }
        }
    }

    // Intake.
    let deliveries_24h = count(
        tx,
        "SELECT COUNT(*) FROM webhook_deliveries WHERE factory_id = ?1 AND received_at >= ?2",
        params![f, now - DAY],
    )?;
    let failed_deliveries = count(
        tx,
        "SELECT COUNT(*) FROM webhook_deliveries WHERE factory_id = ?1 AND received_at >= ?2 AND status = 'failed'",
        params![f, now - DAY],
    )?;
    let refused: Vec<&Refusal> = i
        .refusals
        .iter()
        .filter(|r| &r.factory == f && now - r.at <= DAY)
        .collect();
    for r in refused.iter().rev().take(10) {
        let what = if r.reason == "credential" {
            "a bad signature or token"
        } else {
            "a setup problem (a missing secret or unknown scheme)"
        };
        needs.push(need(
            "refused-delivery",
            f,
            r.at,
            format!("A delivery to {} {} was refused for {what}", r.source_kind, r.source),
            json!({ "source": r.source, "sourceKind": r.source_kind }),
        ));
    }

    // Scores over the last 7 days.
    let (judged, passed): (i64, i64) = tx.query_row(
        "SELECT COUNT(*), ifnull(SUM(sc.passed), 0) FROM scores sc
         JOIN scorer_samples sm ON sm.id = sc.sample_id
         WHERE sc.factory_id = ?1 AND sc.created_at >= ?2 AND sm.superseded_at IS NULL",
        params![f, now - 7 * DAY],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let blocked = count(
        tx,
        "SELECT COUNT(*) FROM runs WHERE factory_id = ?1 AND scoring_blocked IS NOT NULL",
        [f],
    )?;
    if blocked > 0 {
        attention.push(reason(
            "attention",
            "scoring-stalled",
            format!("scoring is blocked on {blocked} run(s)"),
        ));
    }

    // The last run.
    let last: Option<(String, String, i64)> = rusqlite::OptionalExtension::optional(tx.query_row(
        "SELECT id, status, created_at FROM runs WHERE factory_id = ?1 ORDER BY created_at DESC, rowid DESC LIMIT 1",
        [f],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    ))?;

    // The definition.
    let mut definition = Map::new();
    match i.checked {
        Some(c) => {
            let r = &c.report;
            definition.insert("valid".into(), json!(r.valid));
            definition.insert("errors".into(), json!(r.errors));
            definition.insert("warnings".into(), json!(r.warnings));
            if let Some(d) = r.diagnostics.iter().find(|d| d.severity == Severity::Error) {
                definition.insert("firstError".into(), serde_json::to_value(d).unwrap_or(Value::Null));
                broken.push(reason(
                    "broken",
                    "invalid",
                    format!(
                        "the tree does not validate: {} in {}: {}",
                        d.rule,
                        if d.file.is_empty() { "the tree" } else { &d.file },
                        d.message
                    ),
                ));
                needs.push(need(
                    "invalid",
                    f,
                    now,
                    format!("Factory {f} does not validate: {}", d.message),
                    json!({}),
                ));
            }
            // Each stage's runner needs an endpoint.
            for (name, worker) in stage_runners(c) {
                if !endpoints.contains(&name) {
                    broken.push(reason(
                        "broken",
                        "no-endpoint",
                        format!("worker {worker} runs on runner {name}, which has no endpoint"),
                    ));
                }
            }
            // Every secret the files name must be set.
            let mut missing: Vec<String> = secret_places(&c.tree)
                .into_iter()
                .map(|p| p.name)
                .filter(|n| !(i.is_set)(n))
                .collect();
            missing.sort();
            missing.dedup();
            if !missing.is_empty() {
                broken.push(reason(
                    "broken",
                    "secret-unset",
                    format!("secret(s) not set in forge serve's environment: {}", missing.join(", ")),
                ));
            }
        }
        None => {
            definition.insert("valid".into(), json!(false));
            broken.push(reason("broken", "unreadable", "the factory's files could not be read"));
        }
    }
    if let Some(g) = i.git {
        definition.insert("git".into(), g.clone());
        if g["dirty"].as_bool() == Some(true) {
            attention.push(reason("attention", "dirty", "the tree has uncommitted changes"));
        }
    }

    let health = if !i.row.enabled {
        "disabled"
    } else if !broken.is_empty() {
        "broken"
    } else if !attention.is_empty() {
        "attention"
    } else {
        "healthy"
    };
    let mut reasons = broken;
    reasons.extend(attention);
    let mut out = json!({
        "factory": f,
        "displayName": i.row.display_name,
        "enabled": i.row.enabled,
        "health": health,
        "reasons": reasons,
        "runs": { "running": running, "gated": gated, "failed24h": failed_24h, "done24h": done_24h },
        "gates": { "open": open_gates },
        "queue": { "ready": ready },
        "runners": {
            "machinesOnline": machines_online,
            "endpoints": endpoints.len(),
            "unserved": unserved,
        },
        "intake": {
            "deliveries24h": deliveries_24h,
            "failed24h": failed_deliveries,
            "refused24h": refused.len(),
        },
        "scores": { "judged7d": judged, "passed7d": passed, "blockedRuns": blocked },
        "definition": definition,
        "thresholds": th.json(),
        "computedAt": runs::time(now),
    });
    if let Some(at) = oldest_gate {
        out["gates"]["oldestOpenedAt"] = json!(runs::time(at));
    }
    if let Some(at) = oldest_ready {
        out["queue"]["oldestReadyAt"] = json!(runs::time(at));
    }
    if judged > 0 {
        out["scores"]["passRate"] = json!(passed as f64 / judged as f64);
    }
    if let Some((id, st, at)) = last {
        out["lastRun"] = json!({ "id": id, "status": st, "createdAt": runs::time(at) });
    }
    if !i.row.enabled {
        // A disabled factory asks nothing of anyone.
        needs.clear();
    }
    Ok((out, needs))
}

/// Seven daily buckets, oldest first, for `getFactoryStatus`: runs started and failed,
/// deliveries, the longest wait of a claimed session, and the pass rate.
pub fn series(tx: &Transaction, factory: &str, now: i64) -> R<Value> {
    let day0 = now - now.rem_euclid(DAY) - 6 * DAY;
    let mut days = Vec::new();
    for d in 0..7 {
        let from = day0 + d * DAY;
        let to = from + DAY;
        let started = count(
            tx,
            "SELECT COUNT(*) FROM runs WHERE factory_id = ?1 AND created_at >= ?2 AND created_at < ?3",
            params![factory, from, to],
        )?;
        let failed = count(
            tx,
            "SELECT COUNT(*) FROM runs WHERE factory_id = ?1 AND status = 'failed' AND updated_at >= ?2 AND updated_at < ?3",
            params![factory, from, to],
        )?;
        let deliveries = count(
            tx,
            "SELECT COUNT(*) FROM webhook_deliveries WHERE factory_id = ?1 AND received_at >= ?2 AND received_at < ?3",
            params![factory, from, to],
        )?;
        let wait: Option<i64> = tx.query_row(
            "SELECT MAX(claimed_at - created_at) FROM sessions
             WHERE factory_id = ?1 AND claimed_at >= ?2 AND claimed_at < ?3",
            params![factory, from, to],
            |r| r.get(0),
        )?;
        let (judged, passed): (i64, i64) = tx.query_row(
            "SELECT COUNT(*), ifnull(SUM(sc.passed), 0) FROM scores sc
             JOIN scorer_samples sm ON sm.id = sc.sample_id
             WHERE sc.factory_id = ?1 AND sc.created_at >= ?2 AND sc.created_at < ?3 AND sm.superseded_at IS NULL",
            params![factory, from, to],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let mut v = json!({
            "day": runs::time(from)[..10].to_string(),
            "runs": started,
            "failed": failed,
            "deliveries": deliveries,
            "judged": judged,
            "passed": passed,
        });
        if let Some(w) = wait {
            v["longestWaitSeconds"] = json!(w / 1000);
        }
        days.push(v);
    }
    Ok(json!(days))
}

/// Sorts factory statuses with the ones that need attention first and disabled ones last.
pub fn sort(rows: &mut [Value]) {
    let rank = |v: &Value| match v["health"].as_str() {
        Some("broken") => 0,
        Some("attention") => 1,
        Some("healthy") => 2,
        _ => 3,
    };
    rows.sort_by(|a, b| {
        rank(a)
            .cmp(&rank(b))
            .then_with(|| a["factory"].as_str().cmp(&b["factory"].as_str()))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thresholds_default_and_override() {
        assert_eq!(Thresholds::of(None), Thresholds::default());
        let f = json!({ "x-forge": { "status": { "gateMinutes": 240, "readyMinutes": 0 } } });
        let t = Thresholds::of(Some(&f));
        assert_eq!(t.gate_minutes, 240);
        assert_eq!(t.ready_minutes, 10, "a non-positive value keeps the default");
        assert_eq!(t.failure_hours, 24);
    }

    #[test]
    fn sorting_puts_trouble_first() {
        let mut rows = vec![
            json!({ "factory": "a", "health": "healthy" }),
            json!({ "factory": "b", "health": "disabled" }),
            json!({ "factory": "c", "health": "broken" }),
            json!({ "factory": "d", "health": "attention" }),
        ];
        sort(&mut rows);
        let order: Vec<&str> = rows.iter().map(|r| r["factory"].as_str().unwrap()).collect();
        assert_eq!(order, ["c", "d", "a", "b"]);
    }
}
