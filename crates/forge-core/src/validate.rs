//! `validateFactory`: schema checks on every file, then the cross-file invariants of spec §5 as
//! listed in `design/phases/01-read.md`.

use crate::blueprint::{Blueprint, Prompt};
use crate::cron;
use crate::diagnostics::{Report, Severity, Sink};
use crate::loader::{self, Tree};
use crate::schemas::{self, FileKind};
use crate::yaml::{Document, escape_pointer};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

/// A tree after validation.
#[derive(Debug, Clone)]
pub struct Checked {
    pub tree: Tree,
    pub blueprint: Option<Blueprint>,
    pub report: Report,
}

pub fn check(root: &Path) -> Checked {
    let mut sink = Sink::default();
    let tree = loader::load(root, &mut sink);
    let mut blueprint = None;
    if let Some(f) = tree.factory.as_ref().and_then(|f| f.data.as_ref()) {
        match f.value.get("schemaVersion") {
            Some(Value::String(v)) if v == "0.1" => {
                let mut c = Ctx::new(&tree, f, &mut sink);
                c.run();
                blueprint = c.blueprint;
            }
            // Rules differ per version, so nothing else is checked against an unknown one.
            other => sink.push(
                Severity::Error,
                "schema-version",
                "factory.yaml",
                "/schemaVersion",
                f.pos("/schemaVersion"),
                match other {
                    None => "factory.yaml has no schemaVersion; this server reads 0.1".to_string(),
                    Some(Value::Number(n)) if n.to_string() == "0.1" => {
                        "schemaVersion is the number 0.1; write it as the string \"0.1\"".to_string()
                    }
                    Some(v) => format!("schemaVersion is {v}; this server reads \"0.1\""),
                },
            ),
        }
    }
    Checked {
        tree,
        blueprint,
        report: Report::from_diagnostics(sink.items),
    }
}

/// Trigger filter keys Forge knows per provider. Keys are the ones Warp documents for its
/// providers (docs.warp.dev/factories/automation-triggers), except `webhook`, which is Forge's
/// binding of a trigger to `webhooks/<name>.yaml` (design/spec-gaps.md).
pub fn known_filter_keys(provider: &str) -> Option<&'static [&'static str]> {
    Some(match provider {
        "github" => &[
            "repos",
            "labels",
            "assignees",
            "authors",
            "keywords",
            "skip_bots",
            "mentioned",
            "base_branches",
            "pr_numbers",
            "paths",
            "reviewers",
            "reviewer_teams",
            "review_states",
            "branches",
            "conclusions",
            "workflows",
            "states",
            "contexts",
        ],
        "gitlab" => &["repos", "actions", "base_branches", "branches", "keywords"],
        "linear" => &[
            "team_ids",
            "teams",
            "project_ids",
            "labels",
            "state_ids",
            "assignee_ids",
            "mentioned_user_ids",
            "creator_ids",
            "issue_ids",
            "keywords",
        ],
        "jira" => &["project_keys", "labels", "status_ids", "keywords", "jql"],
        // `channels` and `teams` are the spellings in Warp's own example factories.
        "slack" => &[
            "channel_ids",
            "channels",
            "user_ids",
            "keywords",
            "emojis",
            "item_user_ids",
            // Forge's own: the slash command, such as `/forge`, for `slash_command` events.
            "commands",
        ],
        "teams" => &["team_ids", "channel_ids", "user_ids", "keywords"],
        "azure_devops" => &[
            "repos",
            "base_branches",
            "mentioned",
            "work_item_types",
            "labels",
            "assignees",
            "authors",
        ],
        "webhook" => &["webhook", "payload"],
        "schedule" => &[],
        _ => return None,
    })
}

const STAGE_OVERRIDES: [&str; 6] = ["model", "harness", "runner", "secrets", "mcpServers", "requiredRepos"];

struct Ctx<'a> {
    tree: &'a Tree,
    sink: &'a mut Sink,
    f: &'a Document,
    workers: BTreeSet<&'a str>,
    foreman: Option<&'a str>,
    blueprint: Option<Blueprint>,
    allow: BTreeSet<String>,
}

const FACTORY: &str = "factory.yaml";

fn s(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_string)
}

impl<'a> Ctx<'a> {
    fn new(tree: &'a Tree, f: &'a Document, sink: &'a mut Sink) -> Self {
        let workers = tree.workers.iter().map(|w| w.id.as_str()).collect();
        let foremen: Vec<&str> = tree
            .workers
            .iter()
            .filter(|w| {
                w.data
                    .as_ref()
                    .is_some_and(|m| m.front.value.get("workerRole").and_then(Value::as_str) == Some("foreman"))
            })
            .map(|w| w.id.as_str())
            .collect();
        let allow = f
            .value
            .get("secrets")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default();
        Ctx {
            tree,
            sink,
            f,
            workers,
            foreman: if foremen.len() == 1 { Some(foremen[0]) } else { None },
            blueprint: Blueprint::read(&f.value),
            allow,
        }
    }

    fn push(
        &mut self,
        sev: Severity,
        rule: &str,
        file: &str,
        doc: Option<&Document>,
        pointer: &str,
        msg: impl Into<String>,
    ) {
        let pos = doc.and_then(|d| d.pos(pointer));
        self.sink.push(sev, rule, file, pointer, pos, msg);
    }

    fn err(&mut self, rule: &str, file: &str, doc: Option<&Document>, pointer: &str, msg: impl Into<String>) {
        self.push(Severity::Error, rule, file, doc, pointer, msg);
    }

    fn warn(&mut self, rule: &str, file: &str, doc: Option<&Document>, pointer: &str, msg: impl Into<String>) {
        self.push(Severity::Warning, rule, file, doc, pointer, msg);
    }

    fn run(&mut self) {
        self.schema_checks();
        self.repositories();
        self.workers();
        self.blueprint_rules();
        self.automations();
        self.intake_providers();
        self.forge_hosts();
        self.webhooks();
        self.scorers();
        self.suites();
        self.secrets_and_mcp();
        self.skills();
        self.context();
        self.budget();
        self.status_thresholds();
        self.contributions();
    }

    // ---- contributions (phase 10) -------------------------------------------------------

    /// `x-forge.repositoryPolicy` and `x-forge.branchPrefix` in `factory.yaml`, each worker's
    /// `x-forge.contribute`, each stage's `x-forge.openPullRequest`, and each automation's
    /// `x-forge.repository` and `x-forge.repositoryLabels`.
    fn contributions(&mut self) {
        let f = self.f;
        for (ptr, msg) in crate::hosts::check_policy(&f.value) {
            self.err("x-forge-repository-policy", FACTORY, Some(f), &ptr, msg);
        }
        if let Some(p) = f.value.pointer("/x-forge/branchPrefix")
            && !p.as_str().is_some_and(crate::hosts::branch_prefix_ok)
        {
            self.err(
                "x-forge-branch-prefix",
                FACTORY,
                Some(f),
                "/x-forge/branchPrefix",
                "x-forge.branchPrefix must be a plain branch prefix, such as `forge/`",
            );
        }
        let t = self.tree;
        let mut contributing = false;
        for w in &t.workers {
            let Some(m) = &w.data else { continue };
            let v = m.front.value.pointer("/x-forge/contribute");
            match v {
                None | Some(Value::Bool(_)) => {}
                Some(Value::String(s)) if s == "agent" || s == "managed" => {}
                Some(_) => self.err(
                    "x-forge-contribute",
                    &w.file,
                    Some(&m.front),
                    "/x-forge/contribute",
                    "x-forge.contribute must be true, false or `agent`",
                ),
            }
            if crate::hosts::Contribute::of(&m.front.value) != crate::hosts::Contribute::None {
                contributing = true;
            }
        }
        let stages: Vec<(String, Value)> = self
            .blueprint
            .as_ref()
            .map(|bp| {
                bp.stages
                    .iter()
                    .filter_map(|st| f.value.pointer(&st.pointer).map(|n| (st.pointer.clone(), n.clone())))
                    .collect()
            })
            .unwrap_or_default();
        for (ptr, node) in stages {
            let Some(o) = node.pointer("/x-forge/openPullRequest") else {
                continue;
            };
            let base = format!("{ptr}/x-forge/openPullRequest");
            let Some(map) = o.as_object() else {
                self.err(
                    "x-forge-open-pull-request",
                    FACTORY,
                    Some(f),
                    &base,
                    "x-forge.openPullRequest must be a mapping",
                );
                continue;
            };
            for (k, v) in map {
                let ok = match k.as_str() {
                    "title" => v.is_string(),
                    "draft" => v.is_boolean(),
                    "labels" | "reviewers" => v.as_array().is_some_and(|a| a.iter().all(Value::is_string)),
                    _ => {
                        self.warn(
                            "x-forge-open-pull-request",
                            FACTORY,
                            Some(f),
                            &format!("{base}/{k}"),
                            format!("x-forge.openPullRequest.{k} is not a setting the server knows; it is ignored"),
                        );
                        true
                    }
                };
                if !ok {
                    self.err(
                        "x-forge-open-pull-request",
                        FACTORY,
                        Some(f),
                        &format!("{base}/{k}"),
                        format!("x-forge.openPullRequest.{k} has the wrong type"),
                    );
                }
            }
            if !contributing {
                self.warn(
                    "x-forge-open-pull-request",
                    FACTORY,
                    Some(f),
                    &base,
                    "a stage opens a pull request, but no worker sets x-forge.contribute, so no branch is ever pushed",
                );
            }
        }
        for a in &t.automations {
            let Some(m) = &a.data else { continue };
            let v = &m.front.value;
            if let Some(r) = v.pointer("/x-forge/repository")
                && r.as_str() != Some("delivery")
            {
                self.err(
                    "x-forge-repository",
                    &a.file,
                    Some(&m.front),
                    "/x-forge/repository",
                    "x-forge.repository must be `delivery`",
                );
            }
            if let Some(l) = v.pointer("/x-forge/repositoryLabels") {
                let prefix_ok = l.get("prefix").is_none_or(Value::is_string);
                let map_ok = l.get("map").is_none_or(|m| {
                    m.as_object().is_some_and(|m| {
                        m.values()
                            .all(|t| t.as_str().is_some_and(|t| crate::hosts::parse_path(t).is_ok()))
                    })
                });
                if !l.is_object() || !prefix_ok || !map_ok {
                    self.err(
                        "x-forge-repository-labels",
                        &a.file,
                        Some(&m.front),
                        "/x-forge/repositoryLabels",
                        "x-forge.repositoryLabels takes `prefix` (a string) and `map` (label to host/owner/name)",
                    );
                }
            }
        }
    }

    fn context(&mut self) {
        let f = self.f;
        let Some(context) = f.value.pointer("/x-forge/context") else {
            return;
        };
        let Some(settings) = context.as_object() else {
            self.err(
                "context",
                FACTORY,
                Some(f),
                "/x-forge/context",
                "x-forge.context must be a mapping",
            );
            return;
        };
        for (key, value) in settings {
            let pointer = format!("/x-forge/context/{key}");
            match key.as_str() {
                "repositoryRoot" | "skillCatalog" if !value.is_boolean() => {
                    self.err(
                        "context",
                        FACTORY,
                        Some(f),
                        &pointer,
                        format!("{key} must be a boolean"),
                    );
                }
                "directory"
                    if context["repositoryRoot"] != true
                        || !value.as_str().is_some_and(crate::runs::plain_context_directory) =>
                {
                    self.err(
                        "context-directory",
                        FACTORY,
                        Some(f),
                        &pointer,
                        "directory requires repositoryRoot: true and a relative directory inside the checkout",
                    );
                }
                "repositoryRoot" | "skillCatalog" | "directory" => {}
                _ => self.warn(
                    "context",
                    FACTORY,
                    Some(f),
                    &pointer,
                    format!("Unknown context setting {key} is ignored"),
                ),
            }
        }
    }

    // ---- x-forge.status (phase 11) ----------------------------------------------------------

    /// `x-forge.status` holds the fleet health thresholds: positive whole numbers.
    fn status_thresholds(&mut self) {
        let f = self.f;
        let Some(b) = f.value.pointer("/x-forge/status") else {
            return;
        };
        let Some(map) = b.as_object() else {
            self.err(
                "x-forge-status",
                FACTORY,
                Some(f),
                "/x-forge/status",
                "x-forge.status must be a mapping",
            );
            return;
        };
        for (k, v) in map {
            let ptr = format!("/x-forge/status/{k}");
            if !crate::fleet::THRESHOLD_KEYS.contains(&k.as_str()) {
                self.warn(
                    "x-forge-status",
                    FACTORY,
                    Some(f),
                    &ptr,
                    format!("x-forge.status.{k} is not a threshold the server knows; it is ignored"),
                );
            } else if v.as_i64().is_none_or(|n| n <= 0) {
                self.err(
                    "x-forge-status",
                    FACTORY,
                    Some(f),
                    &ptr,
                    format!("x-forge.status.{k} must be a positive whole number"),
                );
            }
        }
    }

    // ---- x-forge.budget (phase 2) -----------------------------------------------------------

    /// `x-forge.budget` holds positive whole numbers for the three limits the run engine knows.
    fn budget(&mut self) {
        let f = self.f;
        let Some(b) = f.value.pointer("/x-forge/budget") else {
            return;
        };
        let Some(map) = b.as_object() else {
            self.err(
                "x-forge-budget",
                FACTORY,
                Some(f),
                "/x-forge/budget",
                "x-forge.budget must be a mapping",
            );
            return;
        };
        for (k, v) in map {
            let ptr = format!("/x-forge/budget/{k}");
            if !["maxStageVisits", "maxAttemptsPerVisit", "maxWallClockMinutes"].contains(&k.as_str()) {
                self.warn(
                    "x-forge-budget",
                    FACTORY,
                    Some(f),
                    &ptr,
                    format!("x-forge.budget.{k} is not a budget the server knows; it is ignored"),
                );
            } else if v.as_i64().is_none_or(|n| n <= 0) {
                self.err(
                    "x-forge-budget",
                    FACTORY,
                    Some(f),
                    &ptr,
                    format!("x-forge.budget.{k} must be a positive whole number"),
                );
            }
        }
    }

    fn schema_checks(&mut self) {
        let t = self.tree;
        schemas::check(FileKind::Factory, FACTORY, self.f, self.sink);
        for w in &t.workers {
            if let Some(m) = &w.data {
                schemas::check(FileKind::Worker, &w.file, &m.front, self.sink);
            }
        }
        for a in &t.automations {
            if let Some(m) = &a.data {
                schemas::check(FileKind::Automation, &a.file, &m.front, self.sink);
            }
        }
        for r in &t.runners {
            if let Some(d) = &r.data {
                schemas::check(FileKind::Runner, &r.file, d, self.sink);
            }
        }
        for h in &t.webhooks {
            if let Some(d) = &h.data {
                schemas::check(FileKind::Webhook, &h.file, d, self.sink);
            }
        }
        for sc in &t.scorers {
            if let Some(m) = &sc.data {
                schemas::check(FileKind::Scorer, &sc.file, &m.front, self.sink);
            }
        }
        for su in &t.suites {
            if let Some(d) = &su.suite.data {
                schemas::check(FileKind::Suite, &su.suite.file, d, self.sink);
            }
            for task in &su.tasks {
                if let Some(d) = &task.data {
                    schemas::check(FileKind::Task, &task.file, d, self.sink);
                }
            }
        }
    }

    // ---- §5.1 repositories ------------------------------------------------------------------

    fn forges(&self) -> Vec<String> {
        self.f
            .value
            .get("codeForges")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default()
    }

    /// Declared repositories as (index, effective forge, owner, name).
    fn repos(&self) -> Vec<(usize, Option<String>, String, String)> {
        let forges = self.forges();
        let Some(list) = self.f.value.get("repositories").and_then(Value::as_array) else {
            return Vec::new();
        };
        list.iter()
            .enumerate()
            .filter_map(|(i, r)| {
                let forge = s(r, "codeForge").or_else(|| (forges.len() == 1).then(|| forges[0].clone()));
                Some((i, forge, s(r, "owner")?, s(r, "name")?))
            })
            .collect()
    }

    fn repositories(&mut self) {
        let f = self.f;
        let forges = self.forges();
        if let Some(list) = f.value.get("repositories").and_then(Value::as_array)
            && forges.len() > 1
        {
            for (i, r) in list.iter().enumerate() {
                if r.is_object() && r.get("codeForge").is_none() {
                    self.err(
                        "repository-code-forge",
                        FACTORY,
                        Some(f),
                        &format!("/repositories/{i}"),
                        "codeForges lists more than one forge, so this repository must set codeForge",
                    );
                }
            }
        }
        let mut seen: HashMap<(String, String, String), usize> = HashMap::new();
        for (i, forge, owner, name) in self.repos() {
            let key = (forge.clone().unwrap_or_default(), owner.clone(), name.clone());
            if let Some(first) = seen.get(&key) {
                self.err(
                    "repository-unique",
                    FACTORY,
                    Some(f),
                    &format!("/repositories/{i}"),
                    format!(
                        "{owner}/{name}{} is already declared at /repositories/{first}",
                        forge.map(|f| format!(" on {f}")).unwrap_or_default()
                    ),
                );
            } else {
                seen.insert(key, i);
            }
        }
    }

    fn required_repos(&mut self, file: &str, doc: &Document) {
        let Some(list) = doc.value.get("requiredRepos").and_then(Value::as_array) else {
            return;
        };
        let repos = self.repos();
        for (i, r) in list.iter().enumerate() {
            let (Some(owner), Some(name)) = (s(r, "owner"), s(r, "name")) else {
                continue;
            };
            let pointer = format!("/requiredRepos/{i}");
            let same: Vec<&Option<String>> = repos
                .iter()
                .filter(|(_, _, o, n)| *o == owner && *n == name)
                .map(|(_, f, _, _)| f)
                .collect();
            match s(r, "codeForge") {
                Some(cf) => {
                    // A repository whose forge is unknown (no codeForges, no codeForge) matches any.
                    if !same.iter().any(|f| f.as_deref().is_none_or(|f| f == cf)) {
                        self.err(
                            "required-repos",
                            file,
                            Some(doc),
                            &pointer,
                            format!("factory.yaml declares no repository {owner}/{name} on {cf}"),
                        );
                    }
                }
                None => {
                    let distinct: BTreeSet<&str> = same.iter().filter_map(|f| f.as_deref()).collect();
                    if same.is_empty() {
                        self.err(
                            "required-repos",
                            file,
                            Some(doc),
                            &pointer,
                            format!("factory.yaml declares no repository {owner}/{name}"),
                        );
                    } else if distinct.len() > 1 {
                        self.err(
                            "required-repos-ambiguous",
                            file,
                            Some(doc),
                            &pointer,
                            format!(
                                "{owner}/{name} is declared on {}; set codeForge to pick one",
                                distinct.into_iter().collect::<Vec<_>>().join(" and ")
                            ),
                        );
                    }
                }
            }
        }
    }

    fn runner_ref(&mut self, file: &str, doc: &Document, pointer: &str) {
        let Some(Value::String(name)) = doc.value.pointer(pointer) else {
            return;
        };
        if !self.tree.has_runner(name) {
            let name = name.clone();
            self.err(
                "runner-ref",
                file,
                Some(doc),
                pointer,
                format!("runner `{name}` names runners/{name}.yaml, which does not exist"),
            );
        }
    }

    // ---- §5.2 workers -----------------------------------------------------------------------

    fn workers(&mut self) {
        let t = self.tree;
        let f = self.f;
        self.runner_ref(FACTORY, f, "/workerDefaults/runner");
        self.runner_ref(FACTORY, f, "/scorerDefaults/runner");

        if t.workers.is_empty() {
            self.err(
                "worker-count",
                "workers",
                None,
                "",
                "the factory declares no workers; it needs at least one",
            );
        }
        let foremen: Vec<_> = t
            .workers
            .iter()
            .filter(|w| {
                w.data
                    .as_ref()
                    .is_some_and(|m| m.front.value.get("workerRole").and_then(Value::as_str) == Some("foreman"))
            })
            .collect();
        let parsed = t.workers.iter().all(|w| w.data.is_some());
        if foremen.is_empty() && !t.workers.is_empty() && parsed {
            self.err(
                "foreman-count",
                "workers",
                None,
                "",
                "no worker declares workerRole: foreman; exactly one must",
            );
        }
        if foremen.len() > 1 {
            let names: Vec<&str> = foremen.iter().map(|w| w.id.as_str()).collect();
            for w in &foremen {
                let doc = &w.data.as_ref().unwrap().front;
                self.err(
                    "foreman-count",
                    &w.file,
                    Some(doc),
                    "/workerRole",
                    format!(
                        "{} workers declare foreman ({}); exactly one may",
                        names.len(),
                        names.join(", ")
                    ),
                );
            }
        }

        let has_blueprint = f.value.get("blueprint").is_some();
        let defaults_harness = f.value.pointer("/workerDefaults/harness").is_some_and(Value::is_object);
        for w in &t.workers {
            let Some(m) = &w.data else { continue };
            let doc = &m.front;
            self.runner_ref(&w.file, doc, "/runner");
            self.required_repos(&w.file, doc);
            if let Some(list) = doc.value.get("spawnableBy") {
                if has_blueprint {
                    self.err(
                        "spawnable-by-blueprint",
                        &w.file,
                        Some(doc),
                        "/spawnableBy",
                        "spawnableBy is not allowed when factory.yaml declares a blueprint; the blueprint decides who spawns whom",
                    );
                } else if let Some(items) = list.as_array() {
                    for (i, name) in items.iter().enumerate() {
                        if let Some(name) = name.as_str()
                            && !self.workers.contains(name)
                        {
                            self.err(
                                "spawnable-by-worker",
                                &w.file,
                                Some(doc),
                                &format!("/spawnableBy/{i}"),
                                format!("`{name}` is not a worker directory"),
                            );
                        }
                    }
                }
            }
            if defaults_harness && doc.value.get("model").is_some_and(|m| !m.is_null()) {
                self.warn(
                    "model-drops-harness",
                    &w.file,
                    Some(doc),
                    "/model",
                    "workerDefaults sets harness; this model replaces the whole harness block and drops harness.type",
                );
            }
        }
    }

    // ---- §5.3 blueprint ---------------------------------------------------------------------

    fn blueprint_rules(&mut self) {
        let Some(bp) = self.blueprint.clone() else { return };
        let f = self.f;
        let root = self.tree.root.clone();

        if !self.workers.contains(bp.worker.as_str()) {
            self.err(
                "blueprint-foreman",
                FACTORY,
                Some(f),
                "/blueprint/worker",
                format!(
                    "`{}` is not a worker directory; blueprint.worker names the foreman",
                    bp.worker
                ),
            );
        } else if let Some(fm) = self.foreman
            && bp.worker != fm
        {
            self.err(
                "blueprint-foreman",
                FACTORY,
                Some(f),
                "/blueprint/worker",
                format!("blueprint.worker is `{}`, but the foreman is `{fm}`", bp.worker),
            );
        }

        let mut first: HashMap<&str, &str> = HashMap::new();
        for st in &bp.stages {
            if let Some(prev) = first.get(st.name.as_str()) {
                self.err(
                    "stage-name-unique",
                    FACTORY,
                    Some(f),
                    &st.pointer,
                    format!(
                        "stage `{}` is already declared at {prev}; stage names are unique across the blueprint",
                        st.name
                    ),
                );
            } else {
                first.insert(&st.name, &st.pointer);
            }
            if !st.worker.is_empty() && !self.workers.contains(st.worker.as_str()) {
                self.err(
                    "stage-worker",
                    FACTORY,
                    Some(f),
                    &format!("{}/worker", st.pointer),
                    format!("`{}` is not a worker directory", st.worker),
                );
            }
            if let Some(Prompt::File { path, pointer }) = &st.prompt
                && let Err(why) = loader::resolve_inside(&root, path)
            {
                self.err(
                    "prompt-file",
                    FACTORY,
                    Some(f),
                    pointer,
                    format!("prompt file `{path}`: {why}"),
                );
            }
            for g in &st.gates {
                if g.when.is_some() {
                    self.push(
                        Severity::Note,
                        "gate-when",
                        FACTORY,
                        Some(f),
                        &format!("{}/when", g.pointer),
                        format!(
                            "gate `{}` on stage `{}` opens when an agent decides its `when` holds",
                            g.name, st.name
                        ),
                    );
                }
            }
        }

        for (si, scope) in bp.scopes.iter().enumerate() {
            let siblings: HashMap<&str, usize> = scope
                .stages
                .iter()
                .rev()
                .map(|&i| (bp.stages[i].name.as_str(), i))
                .collect();
            let name = bp.scope_name(si).to_string();
            for e in &scope.start {
                if e.target == "end" {
                    self.err(
                        "start-to",
                        FACTORY,
                        Some(f),
                        &e.pointer,
                        format!("start.to in scope `{name}` cannot name end"),
                    );
                } else if !siblings.contains_key(e.target.as_str()) {
                    self.err(
                        "start-to",
                        FACTORY,
                        Some(f),
                        &e.pointer,
                        format!("start.to names `{}`, which is not a stage in scope `{name}`", e.target),
                    );
                }
            }
            for &i in &scope.stages {
                for e in &bp.stages[i].to {
                    if e.target != "end" && !siblings.contains_key(e.target.as_str()) {
                        self.err(
                            "stage-to",
                            FACTORY,
                            Some(f),
                            &e.pointer,
                            format!(
                                "`{}` is not a stage in scope `{name}`; `to` names a sibling stage or end",
                                e.target
                            ),
                        );
                    }
                }
            }
            // end-reachable: walk valid edges from start.
            let mut reached = false;
            let mut seen: BTreeSet<usize> = BTreeSet::new();
            let mut todo: Vec<usize> = scope
                .start
                .iter()
                .filter_map(|e| siblings.get(e.target.as_str()).copied())
                .collect();
            while let Some(i) = todo.pop() {
                if !seen.insert(i) {
                    continue;
                }
                for e in &bp.stages[i].to {
                    if e.target == "end" {
                        reached = true;
                    } else if let Some(&j) = siblings.get(e.target.as_str()) {
                        todo.push(j);
                    }
                }
            }
            // When start names no valid sibling, start-to already explains the problem.
            let start_ok = scope.start.iter().any(|e| siblings.contains_key(e.target.as_str()));
            if !reached && start_ok {
                self.err(
                    "end-reachable",
                    FACTORY,
                    Some(f),
                    &format!("{}/start", scope.pointer),
                    format!("no path from start reaches end in scope `{name}`"),
                );
            }
        }

        // Worker containment: an edge from each scope's worker to the worker of each nested
        // scope it holds. A cycle, including a scope staffed by its own parent's worker, fails.
        let mut edges: Vec<(String, String, String)> = Vec::new();
        for scope in &bp.scopes {
            if let Some(owner) = scope.owner {
                let parent = &bp.scopes[bp.stages[owner].scope];
                edges.push((
                    parent.worker.clone(),
                    scope.worker.clone(),
                    format!("{}/worker", bp.stages[owner].pointer),
                ));
            }
        }
        let mut graph: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for (a, b, _) in &edges {
            graph.entry(a.as_str()).or_default().insert(b.as_str());
        }
        let reaches = |from: &str, to: &str| {
            let mut stack = vec![from];
            let mut seen = BTreeSet::new();
            while let Some(x) = stack.pop() {
                if x == to {
                    return true;
                }
                if seen.insert(x) {
                    stack.extend(graph.get(x).into_iter().flatten().copied());
                }
            }
            false
        };
        for (a, b, pointer) in &edges {
            if reaches(b, a) {
                self.err(
                    "worker-containment",
                    FACTORY,
                    Some(f),
                    pointer,
                    if a == b {
                        format!("a scope driven by `{a}` holds a nested scope staffed by `{a}` itself")
                    } else {
                        format!("`{a}` contains a scope staffed by `{b}`, which already contains `{a}`")
                    },
                );
            }
        }

        if let Some(fm) = self.foreman {
            for st in &bp.stages {
                if bp.scopes[st.scope].depth >= 1 && st.worker == fm {
                    self.err(
                        "foreman-nested",
                        FACTORY,
                        Some(f),
                        &format!("{}/worker", st.pointer),
                        format!("the foreman `{fm}` cannot be staffed inside a nested scope"),
                    );
                }
            }
        }
    }

    // ---- §5.4 automations -------------------------------------------------------------------

    fn automations(&mut self) {
        let t = self.tree;
        for a in &t.automations {
            let Some(m) = &a.data else { continue };
            let doc = &m.front;
            let v = &doc.value;
            let worker = s(v, "worker");
            let stage = s(v, "stage");
            if worker.is_some() && stage.is_some() {
                self.err(
                    "automation-target",
                    &a.file,
                    Some(doc),
                    "/stage",
                    "an automation names a worker or a stage, not both",
                );
            }
            if let Some(w) = &worker
                && !self.workers.contains(w.as_str())
            {
                self.err(
                    "automation-target",
                    &a.file,
                    Some(doc),
                    "/worker",
                    format!("`{w}` is not a worker directory"),
                );
            }
            if let Some(st) = &stage {
                match &self.blueprint {
                    None => self.err(
                        "automation-stage-blueprint",
                        &a.file,
                        Some(doc),
                        "/stage",
                        "a stage target needs a blueprint in factory.yaml",
                    ),
                    Some(bp) if bp.stage(st).is_none() => self.err(
                        "automation-target",
                        &a.file,
                        Some(doc),
                        "/stage",
                        format!("the blueprint has no stage `{st}`"),
                    ),
                    _ => {}
                }
                for key in STAGE_OVERRIDES {
                    if v.get(key).is_some() {
                        self.err(
                            "automation-stage-overrides",
                            &a.file,
                            Some(doc),
                            &format!("/{key}"),
                            format!(
                                "an automation that targets a stage cannot set `{key}`; the stage's worker decides it"
                            ),
                        );
                    }
                }
            }
            self.runner_ref(&a.file, doc, "/runner");
            self.required_repos(&a.file, doc);
            self.run_secrets(&a.file, doc, worker.as_deref(), stage.as_deref());

            let Some(triggers) = v.get("triggers").and_then(Value::as_array) else {
                continue;
            };
            let mut unnamed = 0;
            for (i, tr) in triggers.iter().enumerate() {
                let tp = format!("/triggers/{i}");
                if let Some(sched) = tr.get("schedule").and_then(Value::as_object) {
                    if let Some(Value::String(expr)) = sched.get("cron")
                        && let Err(why) = cron::parse(expr)
                    {
                        self.err(
                            "cron-expression",
                            &a.file,
                            Some(doc),
                            &format!("{tp}/schedule/cron"),
                            why,
                        );
                    }
                    if !sched.contains_key("name") {
                        unnamed += 1;
                        if unnamed > 1 {
                            self.err(
                                "schedule-name",
                                &a.file,
                                Some(doc),
                                &format!("{tp}/schedule"),
                                "at most one inline schedule per automation may omit schedule.name",
                            );
                        }
                    }
                }
                let Some(filter) = tr.get("filter").and_then(Value::as_object) else {
                    continue;
                };
                let provider = s(tr, "provider").unwrap_or_default();
                match known_filter_keys(&provider) {
                    Some(keys) => {
                        for key in filter.keys() {
                            if !keys.contains(&key.as_str()) && !key.starts_with("x-") {
                                self.warn(
                                    "trigger-filter-unknown",
                                    &a.file,
                                    Some(doc),
                                    &format!("{tp}/filter/{}", escape_pointer(key)),
                                    format!("Forge does not know filter key `{key}` for provider `{provider}`; this trigger will not dispatch"),
                                );
                            }
                        }
                    }
                    None if !filter.is_empty() => self.warn(
                        "trigger-filter-unknown",
                        &a.file,
                        Some(doc),
                        &format!("{tp}/filter"),
                        format!("Forge knows no filter keys for provider `{provider}`; this trigger will not dispatch"),
                    ),
                    None => {}
                }
            }
        }
    }

    /// Each provider an automation trigger names, other than `webhook` and `schedule`, needs
    /// `x-forge.providers.<provider>.secretName`, and `slack`, `linear` and `jira` also need their
    /// type under `integrations`; otherwise the server refuses every event from them.
    fn intake_providers(&mut self) {
        let t = self.tree;
        let f = self.f;
        let integrations: Vec<String> = f
            .value
            .get("integrations")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|i| s(i, "type"))
            .collect();
        for a in &t.automations {
            let Some(m) = &a.data else { continue };
            let doc = &m.front;
            let Some(triggers) = doc.value.get("triggers").and_then(Value::as_array) else {
                continue;
            };
            let mut seen: BTreeSet<String> = BTreeSet::new();
            for (i, tr) in triggers.iter().enumerate() {
                let Some(provider) = s(tr, "provider") else { continue };
                if matches!(provider.as_str(), "webhook" | "schedule") || !seen.insert(provider.clone()) {
                    continue;
                }
                let tp = format!("/triggers/{i}/provider");
                // Only the providers the server takes events from are checked here.
                if !crate::intake::EVENT_PROVIDERS.contains(&provider.as_str()) {
                    continue;
                }
                if !matches!(provider.as_str(), "github" | "gitlab") && !integrations.contains(&provider) {
                    self.warn(
                        "provider-integration",
                        &a.file,
                        Some(doc),
                        &tp,
                        format!(
                            "factory.yaml does not list `{provider}` under integrations, so the server takes no {provider} events and this trigger never fires"
                        ),
                    );
                }
                let named = f
                    .value
                    .pointer(&format!("/x-forge/providers/{provider}/secretName"))
                    .and_then(Value::as_str)
                    .is_some_and(|n| !n.trim().is_empty());
                if !named {
                    self.warn(
                        "provider-secret",
                        &a.file,
                        Some(doc),
                        &tp,
                        format!(
                            "factory.yaml has no x-forge.providers.{provider}.secretName, so the server refuses every {provider} event and this trigger never fires"
                        ),
                    );
                }
            }
        }
    }

    /// `x-forge.forgeHosts` maps a host name to a kind of code host. A value that names no kind
    /// is ignored by the server, so the host stays unknown.
    fn forge_hosts(&mut self) {
        let f = self.f;
        let Some(v) = f.value.pointer("/x-forge/forgeHosts") else {
            return;
        };
        let Some(map) = v.as_object() else {
            self.err(
                "x-forge-forge-hosts",
                FACTORY,
                Some(f),
                "/x-forge/forgeHosts",
                "x-forge.forgeHosts must map host names to a kind of code host",
            );
            return;
        };
        let kinds = crate::hosts::KINDS.join(", ");
        for (host, kind) in map {
            let ptr = format!("/x-forge/forgeHosts/{}", escape_pointer(host));
            let ok = kind.as_str().is_some_and(|k| crate::hosts::KINDS.contains(&k));
            if !ok {
                self.err(
                    "x-forge-forge-hosts",
                    FACTORY,
                    Some(f),
                    &ptr,
                    format!("x-forge.forgeHosts.{host} must be one of {kinds}; the server ignores any other value"),
                );
            }
            if host.contains(['/', '@']) || host.trim().is_empty() {
                self.err(
                    "x-forge-forge-hosts",
                    FACTORY,
                    Some(f),
                    &ptr,
                    format!("`{host}` must be a bare host name, such as git.example.com"),
                );
            }
        }
    }

    /// A delivery's run holds only `x-forge.runSecrets`, else its target worker's secrets. Warns
    /// when a stage the run can reach needs a secret outside that cap.
    fn run_secrets(&mut self, file: &str, doc: &Document, worker: Option<&str>, stage: Option<&str>) {
        let v = &doc.value;
        let named = crate::runs::run_secrets(v);
        if let Some(list) = v.pointer("/x-forge/runSecrets").and_then(Value::as_array) {
            for (i, name) in list.iter().enumerate() {
                if let Some(name) = name.as_str() {
                    self.secret(file, doc, &format!("/x-forge/runSecrets/{i}"), name);
                }
            }
        }
        let external = v
            .get("triggers")
            .and_then(Value::as_array)
            .is_some_and(|t| t.iter().any(|tr| tr.get("provider").is_some()));
        if !external {
            return;
        }
        let factory = &self.f.value;
        // A stage target runs its stage's worker as declared; any other target runs the
        // automation's worker (else the blueprint's) with the automation's overrides.
        let target = match stage {
            Some(_) => None,
            None => worker
                .map(str::to_string)
                .or_else(|| self.blueprint.as_ref().map(|b| b.worker.clone())),
        };
        let resolved = |name: &str| -> Vec<String> {
            self.tree
                .workers
                .iter()
                .find(|w| w.id == name)
                .and_then(|w| w.data.as_ref())
                .and_then(|m| crate::resolve::resolve(factory, name, &m.front.value).ok())
                .and_then(|r| {
                    if target.as_deref() == Some(name) {
                        crate::resolve::apply_automation(factory, r, v).ok()
                    } else {
                        Some(r)
                    }
                })
                .map(|r| r.secrets)
                .unwrap_or_default()
        };
        // (where, worker) pairs the run can start sessions for.
        let mut reach: Vec<(String, String)> = Vec::new();
        let bp = self.blueprint.as_ref();
        let first: Vec<String> = match (stage, &target, bp) {
            (Some(st), _, Some(bp)) if bp.stage(st).is_some() => vec![st.to_string()],
            (None, Some(w), Some(bp)) if *w == bp.worker => {
                bp.scopes[0].start.iter().map(|e| e.target.clone()).collect()
            }
            (None, Some(w), _) => {
                reach.push((format!("worker `{w}`"), w.clone()));
                Vec::new()
            }
            _ => return,
        };
        if let Some(bp) = bp {
            let mut stages = BTreeSet::new();
            let mut scopes = BTreeSet::new();
            if !first.is_empty() && stage.is_none() {
                scopes.insert(0);
            }
            for f in &first {
                let (a, b) = bp.reachable(f);
                stages.extend(a);
                scopes.extend(b);
            }
            for i in stages {
                let st = &bp.stages[i];
                reach.push((format!("stage `{}`", st.name), st.worker.clone()));
            }
            for sc in scopes {
                reach.push((
                    format!("routing in `{}`", bp.scope_name(sc)),
                    bp.scopes[sc].worker.clone(),
                ));
            }
        }
        let cap = match named {
            Some(c) => c,
            None => match (stage, &target) {
                (Some(st), _) => match bp.and_then(|b| b.stage(st)) {
                    Some(s) => resolved(&s.worker.clone()),
                    None => return,
                },
                (None, Some(w)) => resolved(w),
                _ => return,
            },
        };
        let mut seen = BTreeSet::new();
        for (place, w) in reach {
            for secret in resolved(&w) {
                if !cap.contains(&secret) && seen.insert((w.clone(), secret.clone())) {
                    let pointer = if v.pointer("/x-forge/runSecrets").is_some() {
                        "/x-forge/runSecrets"
                    } else {
                        ""
                    };
                    self.warn(
                        "run-secrets-cap",
                        file,
                        Some(doc),
                        pointer,
                        format!(
                            "{place} uses worker `{w}`, which needs secret `{secret}`, but a run this automation starts from a delivery holds only [{}]; add it to x-forge.runSecrets if the stage should have it",
                            cap.join(", ")
                        ),
                    );
                }
            }
        }
    }

    // ---- §5.6 webhooks ----------------------------------------------------------------------

    fn webhooks(&mut self) {
        let t = self.tree;
        for h in &t.webhooks {
            let Some(doc) = &h.data else { continue };
            let Some(Value::String(name)) = doc.value.get("deliveryIdHeader") else {
                continue;
            };
            let token = !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b));
            if !token {
                self.err(
                    "webhook-delivery-id-header",
                    &h.file,
                    Some(doc),
                    "/deliveryIdHeader",
                    "deliveryIdHeader is not a valid HTTP header name",
                );
            } else if ["authorization", "proxy-authorization", "cookie", "set-cookie"]
                .contains(&name.to_ascii_lowercase().as_str())
            {
                self.err(
                    "webhook-delivery-id-header",
                    &h.file,
                    Some(doc),
                    "/deliveryIdHeader",
                    format!("`{name}` carries credentials and cannot be the delivery id header"),
                );
            }
        }
    }

    // ---- §5.7 scorers -----------------------------------------------------------------------

    fn scorers(&mut self) {
        let t = self.tree;
        let default_model = self
            .f
            .value
            .pointer("/scorerDefaults/model")
            .and_then(Value::as_str)
            .is_some_and(|m| !m.trim().is_empty());
        let mut names: HashMap<String, String> = HashMap::new();
        for sc in &t.scorers {
            let Some(m) = &sc.data else { continue };
            let doc = &m.front;
            let v = &doc.value;
            if m.body.trim().is_empty() {
                self.err(
                    "scorer-body",
                    &sc.file,
                    None,
                    "",
                    "the scorer's Markdown body is its rubric and must not be empty",
                );
            }
            if let Some(name) = s(v, "name") {
                if name == crate::bench::CORRECTNESS {
                    self.err(
                        "scorer-name-reserved",
                        &sc.file,
                        Some(doc),
                        "/name",
                        format!("scorer name `{name}` is Forge's benchmark correctness judge; choose another"),
                    );
                } else if let Some(other) = names.get(&name) {
                    self.err(
                        "scorer-name-unique",
                        &sc.file,
                        Some(doc),
                        "/name",
                        format!("scorer name `{name}` is already used by {other}"),
                    );
                } else {
                    names.insert(name, sc.file.clone());
                }
            }
            if let Some(list) = v.get("workers").and_then(Value::as_array) {
                for (i, w) in list.iter().enumerate() {
                    if let Some(w) = w.as_str()
                        && !self.workers.contains(w)
                    {
                        self.err(
                            "scorer-target",
                            &sc.file,
                            Some(doc),
                            &format!("/workers/{i}"),
                            format!("`{w}` is not a worker directory"),
                        );
                    }
                }
            }
            if let Some(list) = v.get("stages").and_then(Value::as_array) {
                if self.blueprint.is_none() {
                    self.err(
                        "scorer-target",
                        &sc.file,
                        Some(doc),
                        "/stages",
                        "a scorer that targets stages needs a blueprint in factory.yaml",
                    );
                } else {
                    for (i, st) in list.iter().enumerate() {
                        if let Some(st) = st.as_str()
                            && self.blueprint.as_ref().unwrap().stage(st).is_none()
                        {
                            self.err(
                                "scorer-target",
                                &sc.file,
                                Some(doc),
                                &format!("/stages/{i}"),
                                format!("the blueprint has no stage `{st}`"),
                            );
                        }
                    }
                }
            }
            if let (Some(labels), Some(pass)) = (
                v.get("labels").and_then(Value::as_array),
                v.get("passingScore").and_then(Value::as_f64),
            ) {
                let mut seen = BTreeSet::new();
                let (mut above, mut below) = (false, false);
                for (i, l) in labels.iter().enumerate() {
                    if let Some(val) = l.get("value").and_then(Value::as_str)
                        && !seen.insert(val.to_string())
                    {
                        self.err(
                            "scorer-labels",
                            &sc.file,
                            Some(doc),
                            &format!("/labels/{i}/value"),
                            format!("label `{val}` appears more than once"),
                        );
                    }
                    if let Some(score) = l.get("score").and_then(Value::as_f64) {
                        if score >= pass {
                            above = true;
                        } else {
                            below = true;
                        }
                    }
                }
                if labels.len() >= 2 && !(above && below) {
                    self.err(
                        "scorer-labels",
                        &sc.file,
                        Some(doc),
                        "/labels",
                        format!("labels need at least one score at or above passingScore ({pass}) and one below it"),
                    );
                }
            }
            let own_model = v
                .get("model")
                .and_then(Value::as_str)
                .is_some_and(|m| !m.trim().is_empty());
            if !own_model && !default_model {
                self.err(
                    "scorer-model",
                    &sc.file,
                    Some(doc),
                    "",
                    "no model: set model here or scorerDefaults.model in factory.yaml",
                );
            }
            self.runner_ref(&sc.file, doc, "/runner");
        }
    }

    // ---- §5.8 benchmarks --------------------------------------------------------------------

    fn suites(&mut self) {
        let t = self.tree;
        let mut names: HashMap<String, String> = HashMap::new();
        for su in &t.suites {
            let file = &su.suite.file;
            let Some(doc) = &su.suite.data else { continue };
            let v = &doc.value;
            if let Some(name) = s(v, "name") {
                if let Some(other) = names.get(&name) {
                    self.err(
                        "suite-name-unique",
                        file,
                        Some(doc),
                        "/name",
                        format!("suite name `{name}` is already used by {other}"),
                    );
                } else {
                    names.insert(name, file.clone());
                }
            }
            if let Some(w) = s(v, "worker")
                && !self.workers.contains(w.as_str())
            {
                self.err(
                    "suite-target",
                    file,
                    Some(doc),
                    "/worker",
                    format!("`{w}` is not a worker directory"),
                );
            }
            if let Some(st) = s(v, "stage") {
                match &self.blueprint {
                    None => self.err(
                        "suite-target",
                        file,
                        Some(doc),
                        "/stage",
                        "a suite that targets a stage needs a blueprint in factory.yaml",
                    ),
                    Some(bp) if bp.stage(&st).is_none() => self.err(
                        "suite-target",
                        file,
                        Some(doc),
                        "/stage",
                        format!("the blueprint has no stage `{st}`"),
                    ),
                    _ => {}
                }
            }
            self.runner_ref(file, doc, "/correctnessScorer/runner");
            if let Some(configs) = v.get("configurations").and_then(Value::as_array) {
                let mut seen = BTreeSet::new();
                for (i, c) in configs.iter().enumerate() {
                    if let Some(name) = s(c, "name")
                        && !seen.insert(name.clone())
                    {
                        self.err(
                            "suite-configurations",
                            file,
                            Some(doc),
                            &format!("/configurations/{i}/name"),
                            format!("configuration `{name}` appears more than once"),
                        );
                    }
                    for (j, o) in c
                        .get("workers")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .enumerate()
                    {
                        if let Some(w) = s(o, "worker")
                            && !self.workers.contains(w.as_str())
                        {
                            self.err(
                                "suite-configurations",
                                file,
                                Some(doc),
                                &format!("/configurations/{i}/workers/{j}/worker"),
                                format!("`{w}` is not a worker directory"),
                            );
                        }
                    }
                }
            }

            // Every listed slug has a file, and every file is listed exactly once.
            let files: BTreeSet<&str> = su.tasks.iter().map(|t| t.id.as_str()).collect();
            let mut listed: BTreeSet<String> = BTreeSet::new();
            for (i, slug) in v
                .get("tasks")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .enumerate()
            {
                let Some(slug) = slug.as_str() else { continue };
                let pointer = format!("/tasks/{i}");
                if !listed.insert(slug.to_string()) {
                    self.err(
                        "benchmark-task-files",
                        file,
                        Some(doc),
                        &pointer,
                        format!("task `{slug}` is listed more than once"),
                    );
                } else if !files.contains(slug) {
                    let dir = file.trim_end_matches("/suite.yaml");
                    self.err(
                        "benchmark-task-files",
                        file,
                        Some(doc),
                        &pointer,
                        format!("task `{slug}` has no file {dir}/tasks/{slug}.yaml"),
                    );
                }
            }
            for task in &su.tasks {
                if !listed.contains(&task.id) {
                    self.err(
                        "benchmark-task-files",
                        &task.file,
                        None,
                        "",
                        format!("this task file is not listed in {file} under tasks"),
                    );
                }
                if let Some(tdoc) = &task.data
                    && tdoc
                        .value
                        .get("startingRepoRefs")
                        .and_then(Value::as_array)
                        .is_none_or(|a| a.is_empty())
                {
                    self.warn(
                        "benchmark-task-no-refs",
                        &task.file,
                        Some(tdoc),
                        "",
                        "the task pins no startingRepoRefs, so trials may start from different code",
                    );
                }
            }
        }
    }

    // ---- secrets and MCP --------------------------------------------------------------------

    fn secrets_and_mcp(&mut self) {
        let t = self.tree;
        let f = self.f;
        if f.value
            .get("mcpServers")
            .and_then(Value::as_object)
            .is_some_and(|m| !m.is_empty())
        {
            self.warn(
                "root-mcp-servers",
                FACTORY,
                Some(f),
                "/mcpServers",
                "Forge ignores root mcpServers at run time; declare servers under workerDefaults, a worker, an automation or a scorer",
            );
        }
        self.mcp(FACTORY, f, "/mcpServers", false);

        // (file, document, pointers to secret-bearing places)
        let mut places: Vec<(&str, &Document, &'static str)> =
            vec![(FACTORY, f, "/workerDefaults"), (FACTORY, f, "/scorerDefaults")];
        for w in &t.workers {
            if let Some(m) = &w.data {
                places.push((&w.file, &m.front, ""));
            }
        }
        for a in &t.automations {
            if let Some(m) = &a.data {
                places.push((&a.file, &m.front, ""));
            }
        }
        for sc in &t.scorers {
            if let Some(m) = &sc.data {
                places.push((&sc.file, &m.front, ""));
            }
        }
        for su in &t.suites {
            if let Some(d) = &su.suite.data {
                places.push((&su.suite.file, d, "/correctnessScorer"));
            }
        }
        for (file, doc, base) in places {
            if let Some(list) = doc.value.pointer(&format!("{base}/secrets")).and_then(Value::as_array) {
                for (i, name) in list.iter().enumerate() {
                    if let Some(name) = name.as_str() {
                        self.secret(file, doc, &format!("{base}/secrets/{i}"), name);
                    }
                }
            }
            self.harness_secret(file, doc, &format!("{base}/harness"));
            self.mcp(file, doc, &format!("{base}/mcpServers"), true);
        }
        for su in &t.suites {
            let Some(d) = &su.suite.data else { continue };
            for (i, c) in d
                .value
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
                    self.harness_secret(&su.suite.file, d, &format!("/configurations/{i}/workers/{j}/harness"));
                }
            }
        }
        for r in &t.runners {
            if let Some(d) = &r.data {
                let p = "/platform/linux/registryCredentialSecretName";
                if let Some(Value::String(name)) = d.value.pointer(p) {
                    let name = name.clone();
                    self.secret(&r.file, d, p, &name);
                }
            }
        }
    }

    fn harness_secret(&mut self, file: &str, doc: &Document, harness: &str) {
        let p = format!("{harness}/auth/secretName");
        if let Some(Value::String(name)) = doc.value.pointer(&p) {
            let name = name.clone();
            self.secret(file, doc, &p, &name);
        }
    }

    fn secret(&mut self, file: &str, doc: &Document, pointer: &str, name: &str) {
        if !self.allow.contains(name) {
            self.warn(
                "secret-not-allowlisted",
                file,
                Some(doc),
                pointer,
                format!("secret `{name}` is not in factory.yaml secrets, so Forge will not send it"),
            );
        }
    }

    /// Checks `headers` and `env` of each server in an `mcpServers` map: `${secret:NAME}`
    /// references must be allowlisted, and values must not look like literal credentials.
    fn mcp(&mut self, file: &str, doc: &Document, pointer: &str, references: bool) {
        let Some(servers) = doc.value.pointer(pointer).and_then(Value::as_object) else {
            return;
        };
        for (server, entry) in servers {
            for part in ["headers", "env"] {
                let Some(map) = entry.get(part).and_then(Value::as_object) else {
                    continue;
                };
                for (key, val) in map {
                    let Some(val) = val.as_str() else { continue };
                    let p = format!("{pointer}/{}/{part}/{}", escape_pointer(server), escape_pointer(key));
                    if references {
                        for name in secret_refs(val) {
                            self.secret(file, doc, &p, &name);
                        }
                    }
                    if looks_like_credential(key, val) {
                        self.warn(
                            "mcp-literal-credential",
                            file,
                            Some(doc),
                            &p,
                            format!("{part} `{key}` looks like a literal credential; use ${{secret:NAME}} and list NAME in factory.yaml secrets"),
                        );
                    }
                }
            }
        }
    }

    // ---- Agent Skills -----------------------------------------------------------------------

    fn skills(&mut self) {
        let t = self.tree;
        for sk in &t.skills {
            let ok = |k: &str| {
                sk.front
                    .as_ref()
                    .and_then(|f| f.get(k))
                    .and_then(Value::as_str)
                    .is_some_and(|v| !v.trim().is_empty())
            };
            let missing: Vec<&str> = ["name", "description"].into_iter().filter(|k| !ok(k)).collect();
            if !missing.is_empty() {
                self.warn(
                    "skill-frontmatter",
                    &sk.file,
                    None,
                    "",
                    format!(
                        "SKILL.md frontmatter has no {} (Agent Skills format)",
                        missing.join(" or ")
                    ),
                );
            }
        }
    }
}

/// Names in `${secret:NAME}` references.
pub fn secret_refs(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = value;
    while let Some(i) = rest.find("${secret:") {
        let after = &rest[i + "${secret:".len()..];
        match after.find('}') {
            Some(j) => {
                out.push(after[..j].to_string());
                rest = &after[j + 1..];
            }
            None => break,
        }
    }
    out
}

/// A heuristic for a credential written into an MCP header or env value. A value built only from
/// `${...}` references, or that reads an environment variable, is not literal.
pub fn looks_like_credential(key: &str, value: &str) -> bool {
    let v = value.trim();
    const PREFIXES: [&str; 14] = [
        "ghp_",
        "gho_",
        "ghs_",
        "ghu_",
        "github_pat_",
        "glpat-",
        "sk-",
        "sk_live_",
        "rk_live_",
        "xoxb-",
        "xoxp-",
        "xoxa-",
        "AKIA",
        "AIza",
    ];
    if PREFIXES.iter().any(|p| {
        v.split(|c: char| c.is_whitespace() || c == '=')
            .any(|w| w.starts_with(p) && w.len() >= p.len() + 8)
    }) {
        return true;
    }
    if v.contains("${") || v.starts_with('$') {
        return false;
    }
    let k = key.to_ascii_lowercase();
    let sensitive = [
        "token",
        "secret",
        "password",
        "passwd",
        "apikey",
        "api_key",
        "api-key",
        "authorization",
        "auth",
        "credential",
        "cookie",
        "private",
    ]
    .iter()
    .any(|w| k.contains(w))
        || k == "key"
        || k.ends_with("_key")
        || k.ends_with("-key");
    let material = v
        .trim_start_matches("Bearer ")
        .trim_start_matches("Basic ")
        .trim_start_matches("token ");
    sensitive && material.len() >= 8 && !material.contains(char::is_whitespace)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_references() {
        assert_eq!(secret_refs("Bearer ${secret:GH} and ${secret:X}"), vec!["GH", "X"]);
        assert!(secret_refs("${env:HOME}").is_empty());
    }

    #[test]
    fn credential_heuristic() {
        assert!(looks_like_credential("Authorization", "Bearer abcdef0123456789"));
        assert!(looks_like_credential("X-Anything", "ghp_abcdefghijklmnop0123"));
        assert!(looks_like_credential("API_KEY", "abcdef0123456789"));
        assert!(looks_like_credential("OPENAI_KEY", "abcdef0123456789"));
        assert!(!looks_like_credential("KEYBOARD_LAYOUT", "us-international"));
        assert!(!looks_like_credential("Authorization", "Bearer ${secret:GH_TOKEN}"));
        assert!(!looks_like_credential("GITHUB_TOKEN", "$GITHUB_TOKEN"));
        assert!(!looks_like_credential("LOG_LEVEL", "debug-verbose-mode"));
        assert!(!looks_like_credential("Accept", "application/json"));
    }

    #[test]
    fn filter_vocabulary() {
        assert!(known_filter_keys("github").unwrap().contains(&"labels"));
        assert!(known_filter_keys("webhook").unwrap().contains(&"webhook"));
        assert!(known_filter_keys("schedule").unwrap().is_empty());
        assert!(known_filter_keys("pagerduty").is_none());
    }
}
