//! The vendored Open Factory Spec v0.2.0 JSON Schemas (`schemas/`, pinned to `131a6e0`).
//!
//! Schema failures become diagnostics. Failures of a schema rule that the spec also names as an
//! invariant get that invariant's rule id (for example `model-xor-harness`), so one problem
//! reports once under one id. Other failures use `schema/<keyword>`.

use crate::diagnostics::{Severity, Sink};
use crate::yaml::{Document, escape_pointer};
use jsonschema::{Registry, Validator, error::ValidationErrorKind};
use serde_json::Value;
use std::sync::OnceLock;

pub const SPEC_COMMIT: &str = "131a6e04ef01c287967a0470a55a9cf48b05b907";

const BASE: &str =
    "https://raw.githubusercontent.com/warpdotdev/open-factory-spec/131a6e04ef01c287967a0470a55a9cf48b05b907/schemas/";

const FILES: [(&str, &str); 12] = [
    (
        "component-exports.schema.json",
        include_str!("../../../schemas/component-exports.schema.json"),
    ),
    (
        "import.schema.json",
        include_str!("../../../schemas/import.schema.json"),
    ),
    (
        "settings.schema.json",
        include_str!("../../../schemas/settings.schema.json"),
    ),
    (
        "common.schema.json",
        include_str!("../../../schemas/common.schema.json"),
    ),
    (
        "factory.schema.json",
        include_str!("../../../schemas/factory.schema.json"),
    ),
    (
        "worker.schema.json",
        include_str!("../../../schemas/worker.schema.json"),
    ),
    (
        "automation.schema.json",
        include_str!("../../../schemas/automation.schema.json"),
    ),
    (
        "runner.schema.json",
        include_str!("../../../schemas/runner.schema.json"),
    ),
    (
        "webhook.schema.json",
        include_str!("../../../schemas/webhook.schema.json"),
    ),
    (
        "scorer.schema.json",
        include_str!("../../../schemas/scorer.schema.json"),
    ),
    (
        "benchmark-suite.schema.json",
        include_str!("../../../schemas/benchmark-suite.schema.json"),
    ),
    (
        "benchmark-task.schema.json",
        include_str!("../../../schemas/benchmark-task.schema.json"),
    ),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Factory,
    Worker,
    Automation,
    Runner,
    Webhook,
    Scorer,
    Suite,
    Task,
}

impl FileKind {
    fn schema_file(self) -> &'static str {
        match self {
            FileKind::Factory => "factory.schema.json",
            FileKind::Worker => "worker.schema.json",
            FileKind::Automation => "automation.schema.json",
            FileKind::Runner => "runner.schema.json",
            FileKind::Webhook => "webhook.schema.json",
            FileKind::Scorer => "scorer.schema.json",
            FileKind::Suite => "benchmark-suite.schema.json",
            FileKind::Task => "benchmark-task.schema.json",
        }
    }

    const ALL: [FileKind; 8] = [
        FileKind::Factory,
        FileKind::Worker,
        FileKind::Automation,
        FileKind::Runner,
        FileKind::Webhook,
        FileKind::Scorer,
        FileKind::Suite,
        FileKind::Task,
    ];
}

struct Schemas {
    validators: Vec<(FileKind, Validator)>,
}

fn schemas() -> &'static Schemas {
    static S: OnceLock<Schemas> = OnceLock::new();
    S.get_or_init(|| {
        let docs: Vec<(String, Value)> = FILES
            .iter()
            .map(|(name, text)| {
                let mut v: Value = serde_json::from_str(text).expect("vendored schema is JSON");
                let uri = format!("{BASE}{name}");
                // The upstream files omit $id. Supply a stable base for relative refs without
                // changing their vendored contents or permitting network resolution.
                v["$id"] = Value::String(uri.clone());
                (uri, v)
            })
            .collect();
        let mut builder = Registry::new();
        for (uri, v) in &docs {
            builder = builder.add(uri, v.clone()).expect("schema registers");
        }
        let registry: &'static Registry<'static> = Box::leak(Box::new(builder.prepare().expect("schemas resolve")));
        let validators = FileKind::ALL
            .iter()
            .map(|kind| {
                let uri = format!("{BASE}{}", kind.schema_file());
                let root = docs.iter().find(|(u, _)| *u == uri).unwrap().1.clone();
                let v = jsonschema::options()
                    .with_registry(registry)
                    .offline()
                    .build(&root)
                    .unwrap_or_else(|e| panic!("{uri} compiles: {e}"));
                (*kind, v)
            })
            .collect();
        Schemas { validators }
    })
}

/// Forces schema compilation, so a broken vendored schema fails at startup.
pub fn init() {
    schemas();
}

/// Validates one parsed document against its resource schema.
pub fn check(kind: FileKind, file: &str, doc: &Document, sink: &mut Sink) {
    let validator = &schemas().validators.iter().find(|(k, _)| *k == kind).unwrap().1;
    for e in validator.iter_errors(&doc.value) {
        let location = e
            .absolute_keyword_location()
            .map(|u| u.as_str().to_string())
            .unwrap_or_default();
        let fragment = location.split_once('#').map(|(_, f)| f).unwrap_or("");
        let schema_file = location
            .split_once('#')
            .map(|(u, _)| u.rsplit('/').next().unwrap_or(""))
            .unwrap_or("");
        let instance = e.instance_path().as_str().to_string();
        let keyword = e.kind().keyword().to_string();
        let Some(rule) = rule_for(kind, schema_file, fragment, &instance, &keyword) else {
            continue;
        };
        let sensitive = instance.contains("/env/") || instance.contains("/headers/");
        let message = if sensitive {
            e.masked().to_string()
        } else {
            e.to_string()
        };
        match e.kind() {
            ValidationErrorKind::AdditionalProperties { unexpected } => {
                for key in unexpected {
                    let pointer = format!("{instance}/{}", escape_pointer(key));
                    sink.push(
                        Severity::Error,
                        &rule,
                        file,
                        &pointer,
                        doc.pos(&pointer),
                        format!("unknown key `{key}`; extension keys start with `x-`"),
                    );
                }
            }
            _ => sink.push(Severity::Error, &rule, file, &instance, doc.pos(&instance), message),
        }
    }
}

/// Maps a schema failure to a rule id. `None` drops the failure because a cross-file rule
/// reports the same problem with more detail.
fn rule_for(kind: FileKind, schema_file: &str, fragment: &str, instance: &str, keyword: &str) -> Option<String> {
    let named = |id: &str| Some(id.to_string());
    if fragment.contains("/modelXorHarness") {
        return named("model-xor-harness");
    }
    if fragment.contains("/blueprintStageName") {
        return named("stage-name");
    }
    if fragment.starts_with("/$defs/blueprintStage/else/oneOf") {
        return named("stage-shape");
    }
    match (kind, schema_file) {
        (FileKind::Factory, "factory.schema.json") => {
            if fragment == "/properties/schemaVersion/const" {
                return named("schema-version");
            }
            if fragment == "/properties/repositories/uniqueItems" {
                return None; // repository-unique reports it.
            }
        }
        (FileKind::Runner, "runner.schema.json") if fragment.starts_with("/allOf/") => {
            return named("runner-platform");
        }
        (FileKind::Webhook, "webhook.schema.json") => {
            if fragment.starts_with("/allOf/") {
                return named("webhook-signature-scheme");
            }
            if fragment == "/required" {
                return named("webhook-secret-name");
            }
        }
        (FileKind::Automation, "automation.schema.json") => {
            if fragment.starts_with("/allOf/2/") {
                return None; // automation-target and automation-stage-overrides report it.
            }
            if fragment.starts_with("/$defs/trigger/allOf/") {
                return named("trigger-schedule");
            }
            if fragment == "/$defs/inlineSchedule/properties/cron/pattern" {
                return None; // cron-expression reports it.
            }
        }
        (FileKind::Scorer, "scorer.schema.json") => {
            if fragment == "/allOf/0/then/oneOf" || (fragment.starts_with("/allOf/") && keyword == "not") {
                return named("scorer-target");
            }
            if fragment == "/properties/labels/minItems" {
                return named("scorer-labels");
            }
        }
        (FileKind::Suite, "benchmark-suite.schema.json") => {
            if fragment == "/oneOf" {
                return named("suite-target");
            }
            if fragment == "/properties/tasks/uniqueItems" {
                return None; // benchmark-task-files reports it.
            }
        }
        (FileKind::Task, "benchmark-task.schema.json")
            if fragment.starts_with("/properties/startingRepoRefs/items") =>
        {
            return named("starting-repo-ref");
        }
        _ => {}
    }
    let _ = instance;
    Some(format!("schema/{keyword}"))
}
