//! `getFactory`: the spec tree as resources, with the phase that executes each one.

use crate::api_doc::{self, SERVER_PHASE};
use crate::blueprint::{Blueprint, Prompt};
use crate::loader::{self, Loaded, Markdown, SkillScope};
use crate::validate::Checked;
use crate::yaml::Document;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

/// Phases that execute each kind of resource (see `design/phases/`).
pub mod phase {
    pub const FEATURE_RUN: i64 = 2;
    pub const RUNNERS: i64 = 3;
    pub const INTAKE: i64 = 5;
    pub const SCORE: i64 = 6;
    pub const BENCHMARK: i64 = 7;
    pub const PROVIDERS: i64 = 8;
}

/// Trigger providers that phase 5 executes.
const INTAKE_PROVIDERS: [&str; 3] = ["github", "webhook", "schedule"];
/// Trigger providers that phase 8 adds. A trigger for any other provider (Teams, Azure
/// DevOps) validates, but no phase executes it, so its automation reads as inactive.
const PROVIDER_EVENTS: [&str; 4] = ["gitlab", "slack", "linear", "jira"];

fn execution(phase: i64) -> Value {
    json!({ "phase": phase, "active": api_doc::built(phase) })
}

fn mapping(doc: Option<&Document>) -> Value {
    doc.map(|d| d.value.clone())
        .unwrap_or_else(|| Value::Object(Map::new()))
}

fn markdown(m: &Loaded<Markdown>) -> (Value, String) {
    match &m.data {
        Some(md) => (md.front.value.clone(), md.body.clone()),
        None => (Value::Object(Map::new()), String::new()),
    }
}

/// Builds the `FactoryView` body and the tree's entity tag.
pub fn view(checked: &Checked) -> (Value, String) {
    let t = &checked.tree;
    let r = &checked.report;
    let mut files: Vec<(String, String)> = Vec::new();
    let mut out = Map::new();
    out.insert("valid".into(), json!(r.valid));
    out.insert("errors".into(), json!(r.errors));
    out.insert("warnings".into(), json!(r.warnings));
    out.insert("notes".into(), json!(r.notes));
    out.insert("serverPhase".into(), json!(SERVER_PHASE));
    out.insert("builtPhases".into(), json!(api_doc::BUILT_PHASES));

    if let Some(f) = &t.factory {
        files.push((f.file.clone(), f.etag.clone()));
        let doc = mapping(f.data.as_ref());
        out.insert(
            "factory".into(),
            json!({
                "resource": "factory",
                "file": f.file,
                "etag": f.etag,
                "execution": execution(phase::FEATURE_RUN),
                "name": doc.get("name").and_then(Value::as_str).unwrap_or(""),
                "document": doc,
            }),
        );
        if let Some(bp) = &checked.blueprint {
            out.insert(
                "blueprint".into(),
                json!({
                    "resource": "blueprint",
                    "file": f.file,
                    "etag": f.etag,
                    "execution": execution(phase::FEATURE_RUN),
                    "worker": bp.worker,
                }),
            );
        }
    }

    let workers: Vec<Value> = t
        .workers
        .iter()
        .map(|w| {
            files.push((w.file.clone(), w.etag.clone()));
            let (front, body) = markdown(w);
            json!({
                "id": w.id,
                "resource": format!("workers/{}", w.id),
                "file": w.file,
                "etag": w.etag,
                "execution": execution(phase::FEATURE_RUN),
                "role": front.get("workerRole").and_then(Value::as_str).unwrap_or("custom"),
                "frontmatter": front,
                "body": body,
            })
        })
        .collect();
    out.insert("workers".into(), Value::Array(workers));

    let (prompts, stages, gates) = match &checked.blueprint {
        Some(bp) => blueprint_parts(t.root.as_path(), bp, &mut files),
        None => (Vec::new(), Vec::new(), Vec::new()),
    };
    out.insert("prompts".into(), Value::Array(prompts));
    out.insert("stages".into(), Value::Array(stages));
    out.insert("gates".into(), Value::Array(gates));

    let runners: Vec<Value> = t
        .runners
        .iter()
        .map(|rn| {
            files.push((rn.file.clone(), rn.etag.clone()));
            let doc = mapping(rn.data.as_ref());
            let os = doc
                .pointer("/platform/os")
                .and_then(Value::as_str)
                .unwrap_or("linux")
                .to_string();
            json!({
                "id": rn.id,
                "resource": format!("runners/{}", rn.id),
                "file": rn.file,
                "etag": rn.etag,
                "execution": execution(if os == "linux" { phase::RUNNERS } else { phase::PROVIDERS }),
                "os": os,
                "document": doc,
            })
        })
        .collect();
    out.insert("runners".into(), Value::Array(runners));

    let skills: Vec<Value> = t
        .skills
        .iter()
        .map(|sk| {
            files.push((sk.file.clone(), sk.etag.clone()));
            let mut v = json!({
                "name": sk.name,
                "file": sk.file,
                "etag": sk.etag,
                "execution": execution(phase::FEATURE_RUN),
            });
            match &sk.scope {
                SkillScope::Factory => {
                    v["resource"] = json!(format!("skills/{}", sk.name));
                    v["scope"] = json!("factory");
                }
                SkillScope::Worker(w) => {
                    v["resource"] = json!(format!("workers/{w}/skills/{}", sk.name));
                    v["scope"] = json!("worker");
                    v["worker"] = json!(w);
                }
            }
            if let Some(d) = sk
                .front
                .as_ref()
                .and_then(|f| f.get("description"))
                .and_then(Value::as_str)
            {
                v["description"] = json!(d);
            }
            v
        })
        .collect();
    out.insert("skills".into(), Value::Array(skills));

    let automations: Vec<Value> = t
        .automations
        .iter()
        .map(|a| {
            files.push((a.file.clone(), a.etag.clone()));
            let (front, body) = markdown(a);
            // The phase in which every trigger of the automation dispatches.
            let providers: Vec<&str> = front
                .get("triggers")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|tr| tr.get("provider").and_then(Value::as_str))
                .collect();
            let later = providers.iter().any(|p| !INTAKE_PROVIDERS.contains(p));
            let unplanned = providers
                .iter()
                .any(|p| !INTAKE_PROVIDERS.contains(p) && !PROVIDER_EVENTS.contains(p));
            let mut execution = execution(if later { phase::PROVIDERS } else { phase::INTAKE });
            if unplanned {
                execution["active"] = json!(false);
            }
            json!({
                "id": a.id,
                "resource": format!("automations/{}", a.id),
                "file": a.file,
                "etag": a.etag,
                "execution": execution,
                "frontmatter": front,
                "body": body,
            })
        })
        .collect();
    out.insert("automations".into(), Value::Array(automations));

    let webhooks: Vec<Value> = t
        .webhooks
        .iter()
        .map(|h| {
            files.push((h.file.clone(), h.etag.clone()));
            json!({
                "id": h.id,
                "resource": format!("webhooks/{}", h.id),
                "file": h.file,
                "etag": h.etag,
                "execution": execution(phase::INTAKE),
                "document": mapping(h.data.as_ref()),
            })
        })
        .collect();
    out.insert("webhooks".into(), Value::Array(webhooks));

    let scorers: Vec<Value> = t
        .scorers
        .iter()
        .map(|sc| {
            files.push((sc.file.clone(), sc.etag.clone()));
            let (front, body) = markdown(sc);
            let mut v = json!({
                "slug": sc.id,
                "resource": format!("scorers/{}", sc.id),
                "file": sc.file,
                "etag": sc.etag,
                "execution": execution(phase::SCORE),
                "frontmatter": front,
                "body": body,
            });
            if let Some(n) = v["frontmatter"].get("name").and_then(Value::as_str).map(str::to_string) {
                v["name"] = json!(n);
            }
            v
        })
        .collect();
    out.insert("scorers".into(), Value::Array(scorers));

    let benchmarks: Vec<Value> = t
        .suites
        .iter()
        .map(|su| {
            files.push((su.suite.file.clone(), su.suite.etag.clone()));
            let doc = mapping(su.suite.data.as_ref());
            let tasks: Vec<Value> = su
                .tasks
                .iter()
                .map(|task| {
                    files.push((task.file.clone(), task.etag.clone()));
                    json!({
                        "slug": task.id,
                        "resource": format!("benchmarks/{}/tasks/{}", su.suite.id, task.id),
                        "file": task.file,
                        "etag": task.etag,
                        "document": mapping(task.data.as_ref()),
                    })
                })
                .collect();
            let mut v = json!({
                "slug": su.suite.id,
                "resource": format!("benchmarks/{}", su.suite.id),
                "file": su.suite.file,
                "etag": su.suite.etag,
                "execution": execution(phase::BENCHMARK),
                "document": doc,
                "tasks": tasks,
            });
            if let Some(n) = v["document"].get("name").and_then(Value::as_str).map(str::to_string) {
                v["name"] = json!(n);
            }
            v
        })
        .collect();
    out.insert("benchmarks".into(), Value::Array(benchmarks));

    files.sort();
    files.dedup();
    let mut h = Sha256::new();
    h.update(env!("CARGO_PKG_VERSION").as_bytes());
    for (file, etag) in &files {
        h.update(file.as_bytes());
        h.update([0]);
        h.update(etag.as_bytes());
        h.update([0]);
    }
    let hex: String = h.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect();
    (Value::Object(out), format!("\"{hex}\""))
}

fn blueprint_parts(
    root: &std::path::Path,
    bp: &Blueprint,
    files: &mut Vec<(String, String)>,
) -> (Vec<Value>, Vec<Value>, Vec<Value>) {
    let mut prompts = Vec::new();
    let mut seen = BTreeSet::new();
    let mut stages = Vec::new();
    let mut gates = Vec::new();
    for st in &bp.stages {
        let scope = &bp.scopes[st.scope];
        let mut prompt_file = None;
        if let Some(Prompt::File { path, .. }) = &st.prompt
            && let Ok(rel) = loader::resolve_inside(root, path)
        {
            if seen.insert(rel.clone())
                && let Some(etag) = loader::file_etag(root, &rel)
            {
                files.push((rel.clone(), etag.clone()));
                prompts.push(json!({
                    "resource": format!("prompts/{rel}"),
                    "file": rel,
                    "etag": etag,
                    "execution": execution(phase::FEATURE_RUN),
                }));
            }
            prompt_file = Some(rel);
        }
        let mut v = json!({
            "name": st.name,
            "resource": "blueprint",
            "scope": bp.scope_name(st.scope),
            "scopeWorker": scope.worker,
            "worker": st.worker,
            "kind": if st.inner.is_some() { "scope" } else { "leaf" },
            "session": if st.worker == scope.worker { "inline" } else { "child" },
            "to": st.to.iter().map(|e| e.target.clone()).collect::<Vec<_>>(),
            "gates": st.gates.iter().map(|g| g.name.clone()).collect::<Vec<_>>(),
            "execution": execution(phase::FEATURE_RUN),
        });
        if let Some(p) = prompt_file {
            v["prompt"] = json!(p);
        }
        stages.push(v);
        for g in &st.gates {
            let mut gv = json!({
                "stage": st.name,
                "name": g.name,
                "resource": "blueprint",
                "opens": if g.when.is_some() { "when" } else { "every-visit" },
                "prompt": g.prompt,
                "outputs": g.outputs,
                "execution": execution(phase::FEATURE_RUN),
            });
            if let Some(w) = &g.when {
                gv["when"] = json!(w);
            }
            gates.push(gv);
        }
    }
    (prompts, stages, gates)
}
