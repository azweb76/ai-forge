//! Static readiness checks over a pinned repository tree and a factory snapshot.

use crate::snapshot::{Skill, Snapshot};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const LARGE_FILE: u64 = 32 * 1024;
pub(crate) const MAX_DOCUMENTS: usize = 40;
const MAX_EVIDENCE: usize = 32;
const MAX_REFERENCE_LINE: usize = 2_048;
const MAX_REFERENCES_PER_FILE: usize = 256;
const MAX_LINKS_PER_LINE: usize = 32;
const STARTUP: &str = "startup";
const ON_DEMAND: &str = "on-demand";
const SHADOWED: &str = "shadowed";

pub struct Input<'a> {
    pub harness: &'a str,
    pub directory: &'a str,
    pub paths: &'a BTreeMap<String, u64>,
    pub files: &'a BTreeMap<String, String>,
    pub snapshot: &'a Snapshot,
    pub worker: &'a str,
    pub budget: u64,
    pub complete: bool,
}

#[derive(Debug, Serialize)]
pub struct Check {
    pub id: String,
    pub title: String,
    pub status: String,
    pub required: bool,
    pub evidence: Vec<String>,
    pub fix: String,
    pub sources: Vec<Source>,
}

#[derive(Debug, Serialize)]
pub struct Source {
    pub path: String,
    pub mode: String,
    pub tokens: u64,
}

mod discovery;
mod references;
#[cfg(test)]
mod tests;

pub use discovery::wanted_paths;
use discovery::{Candidate, Kind, candidates, parent, within};
use references::assess_references;

impl Check {
    fn new(id: &str, title: &str, fix: &str, required: bool, verified: bool) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            status: if verified { "pass" } else { "unverified" }.into(),
            required,
            evidence: Vec::new(),
            fix: fix.into(),
            sources: Vec::new(),
        }
    }

    fn unknown(&mut self, evidence: impl Into<String>) {
        if self.status == "pass" {
            self.status = "unverified".into();
        }
        self.record(evidence);
    }

    fn fail(&mut self, evidence: impl Into<String>) {
        self.status = "fail".into();
        self.record(evidence);
    }

    fn record(&mut self, evidence: impl Into<String>) {
        if self.evidence.len() < MAX_EVIDENCE {
            self.evidence.push(evidence.into());
        } else if self.evidence.len() == MAX_EVIDENCE {
            self.evidence.push("Additional findings were omitted.".into());
        }
    }

    fn source(&mut self, path: impl Into<String>, mode: &str, bytes: u64) {
        self.sources.push(Source {
            path: path.into(),
            mode: mode.into(),
            tokens: bytes.div_ceil(4),
        });
    }
}

fn frontmatter(text: &str) -> Result<(Option<Value>, &str), ()> {
    let text = text.trim_start_matches('\u{feff}');
    if text.lines().next().is_none_or(|line| line.trim_end() != "---") {
        return Ok((None, text));
    }
    let (front, body) = crate::loader::split_frontmatter(text).map_err(|_| ())?;
    let value = crate::yaml::parse_document(front).map_err(|_| ())?.value;
    if !value.is_object() {
        return Err(());
    }
    Ok((Some(value), body))
}

fn nonblank(value: Option<&Value>) -> Option<&str> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

fn factory_skill_path(skill: &Skill) -> String {
    match skill.worker.as_deref() {
        Some(worker) => format!("factory:workers/{worker}/skills/{}/SKILL.md", skill.name),
        None => format!("factory:skills/{}/SKILL.md", skill.name),
    }
}

fn assess_factory(input: &Input<'_>, guidance: &mut Check, skills: &mut Check, references: &mut Check) {
    if let Some(worker) = input.snapshot.workers.get(input.worker) {
        guidance.source(
            format!("factory:workers/{}/worker.md", input.worker),
            STARTUP,
            worker.body.len() as u64,
        );
    } else {
        guidance.unknown("The selected worker was unavailable in the factory snapshot.");
    }
    let catalog = input
        .snapshot
        .factory
        .pointer("/x-forge/context/skillCatalog")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let effective = input.snapshot.skills_for(input.worker);
    let selected = effective
        .iter()
        .map(|skill| skill.name.as_str())
        .collect::<BTreeSet<_>>();
    for skill in &input.snapshot.skills {
        let path = factory_skill_path(skill);
        if effective.iter().any(|item| std::ptr::eq(*item, skill)) {
            let description = skill
                .description
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty());
            if description.is_none() {
                skills.fail(format!("{path} needs a nonempty description."));
            }
            if catalog {
                let summary_bytes = description
                    .unwrap_or("")
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(240)
                    .map(char::len_utf8)
                    .sum::<usize>();
                skills.source(
                    format!("{path}#catalog"),
                    STARTUP,
                    (skill.name.len() + 30 + summary_bytes) as u64,
                );
                skills.source(&path, ON_DEMAND, skill.content.len() as u64);
                let scope = parent(&path);
                let mut staged = BTreeMap::from([(path.clone(), skill.content.len() as u64)]);
                for (relative, content) in &skill.references {
                    let document = format!("{scope}/{relative}");
                    staged.insert(document.clone(), content.len() as u64);
                    references.source(document, ON_DEMAND, content.len() as u64);
                }
                assess_references(&staged, true, &path, &skill.content, false, references);
                for (relative, content) in &skill.references {
                    assess_references(
                        &staged,
                        true,
                        &format!("{scope}/{relative}"),
                        content,
                        false,
                        references,
                    );
                }
            } else {
                skills.source(path, STARTUP, (skill.name.len() + skill.content.len()) as u64);
            }
        } else if skill.scope == "factory" && selected.contains(skill.name.as_str()) {
            skills.source(path, SHADOWED, skill.content.len() as u64);
        }
    }
}

fn assess_skill(input: &Input<'_>, entry: &Candidate<'_>, skills: &mut Check, references: &mut Check) {
    skills.source(entry.path, ON_DEMAND, entry.bytes);
    let Some(text) = input.files.get(entry.path) else {
        skills.unknown(format!("{} was unavailable for inspection.", entry.path));
        references.unknown(format!("References in {} could not be inspected.", entry.path));
        return;
    };
    let normalized = crate::loader::normalize(text);
    let Ok((Some(metadata), body)) = frontmatter(&normalized) else {
        skills.fail(format!("{} needs valid YAML frontmatter.", entry.path));
        references.unknown(format!(
            "The Markdown body in {} could not be separated from its metadata.",
            entry.path
        ));
        return;
    };
    let name = nonblank(metadata.get("name"));
    let description = nonblank(metadata.get("description"));
    let name_required = input.harness == "codex" || metadata.get("name").is_some();
    if (name_required && name.is_none()) || description.is_none() {
        skills.fail(format!("{} has missing or empty skill metadata.", entry.path));
    }
    if entry.mode == STARTUP
        && metadata.get("disable-model-invocation").and_then(Value::as_bool) != Some(true)
        && let Some(description) = description
    {
        let name = name.unwrap_or_else(|| parent(entry.path).rsplit('/').next().unwrap_or(""));
        skills.source(
            format!("{}#catalog", entry.path),
            STARTUP,
            (name.len() + description.len() + entry.path.len()) as u64,
        );
    }
    assess_references(input.paths, input.complete, entry.path, body, false, references);
}

/// Models committed repository guidance under the harness defaults and Forge's frozen worker
/// prompt and skills. User or system guidance, task-specific prompt data and runtime policy
/// are outside the inputs.
pub fn assess(mut input: Input<'_>) -> Vec<Check> {
    let mut entries = candidates(input.harness, input.directory, input.paths);
    if entries.len() > MAX_DOCUMENTS {
        entries.truncate(MAX_DOCUMENTS);
        input.complete = false;
    }
    let supported = matches!(input.harness, "codex" | "claude-code");
    let verified = supported && input.complete;
    let mut guidance = Check::new(
        "instruction-discovery",
        "Instruction discovery",
        "Add readable instructions to the selected repository scope.",
        true,
        verified,
    );
    let mut skills = Check::new(
        "skill-metadata",
        "Skill metadata",
        "Add valid frontmatter and a concise skill description.",
        true,
        verified,
    );
    let mut references = Check::new(
        "local-references",
        "Local references",
        "Point repository guidance to existing paths in the pinned revision.",
        true,
        verified,
    );
    let mut budget = Check::new(
        "startup-budget",
        "Startup context budget",
        "Shorten startup guidance or move details into on-demand skills.",
        true,
        verified,
    );
    let mut size = Check::new(
        "file-size",
        "Guidance file size",
        "Move lengthy reference material into an on-demand document.",
        false,
        true,
    );
    let overrides = entries
        .iter()
        .filter(|entry| {
            entry.kind == Kind::Override && input.files.get(entry.path).is_none_or(|text| !text.trim().is_empty())
        })
        .map(|entry| entry.directory)
        .collect::<BTreeSet<_>>();
    let claude_scopes = entries
        .iter()
        .filter(|entry| entry.kind == Kind::Instruction)
        .map(|entry| entry.directory)
        .collect::<BTreeSet<_>>();
    let claude_startup = claude_scopes.iter().any(|scope| within(input.directory, scope));
    let mut startup_guidance = false;
    for entry in &mut entries {
        if entry.bytes > LARGE_FILE {
            size.status = "advisory".into();
            size.record(format!("{} is {} bytes.", entry.path, entry.bytes));
        }
        if entry.kind == Kind::Skill {
            assess_skill(&input, entry, &mut skills, &mut references);
            continue;
        }
        let codex_shadow =
            entry.kind == Kind::Instruction && input.harness == "codex" && overrides.contains(entry.directory);
        let claude_shadow = entry.kind == Kind::Fallback
            && (claude_scopes.contains(entry.directory) || (entry.mode == STARTUP && claude_startup));
        if codex_shadow || claude_shadow {
            guidance.source(entry.path, SHADOWED, entry.bytes);
            continue;
        }
        let Some(text) = input.files.get(entry.path) else {
            guidance.unknown(format!("{} was unavailable for inspection.", entry.path));
            references.unknown(format!("References in {} could not be inspected.", entry.path));
            guidance.source(entry.path, entry.mode, entry.bytes);
            continue;
        };
        let normalized;
        let body = if entry.kind == Kind::Rule {
            normalized = crate::loader::normalize(text);
            match frontmatter(&normalized) {
                Ok((metadata, body)) => {
                    if metadata.as_ref().and_then(|meta| meta.get("paths")).is_some() {
                        entry.mode = ON_DEMAND;
                    }
                    body
                }
                // Claude treats malformed rule frontmatter as unscoped.
                Err(()) => text,
            }
        } else {
            text
        };
        if body.trim().is_empty() {
            guidance.source(entry.path, SHADOWED, 0);
            continue;
        }
        if entry.kind == Kind::Fallback {
            guidance.unknown(format!(
                "{} depends on the Claude Code version and project-instruction settings.",
                entry.path
            ));
        }
        startup_guidance |= entry.mode == STARTUP;
        guidance.source(entry.path, entry.mode, body.len() as u64);
        assess_references(
            input.paths,
            input.complete,
            entry.path,
            body,
            input.harness == "claude-code",
            &mut references,
        );
    }
    if verified && guidance.status == "pass" && !startup_guidance {
        guidance.fail("No nonempty startup instruction file applies to the selected directory.");
    }
    assess_factory(&input, &mut guidance, &mut skills, &mut references);

    if !supported {
        guidance.unknown("Repository discovery is unavailable for this harness.");
    }
    if !input.complete {
        guidance.unknown("The pinned tree or guidance reads were incomplete.");
    }

    let tokens: u64 = guidance
        .sources
        .iter()
        .chain(&skills.sources)
        .filter(|source| source.mode == STARTUP)
        .map(|source| source.tokens)
        .fold(0, u64::saturating_add);
    budget.evidence.push(format!(
        "Estimated startup context is {tokens} tokens against a budget of {} (4 bytes per token).",
        input.budget
    ));
    if tokens > input.budget && verified {
        budget.fail("Estimated startup context exceeds the configured budget.");
    } else if guidance.status == "unverified" || skills.status != "pass" || references.status == "unverified" {
        budget.unknown("The startup estimate may omit unavailable guidance or skill metadata.");
    }

    for (check, fallback) in [
        (&mut guidance, "Discovered applicable repository instructions."),
        (
            &mut skills,
            "Checked metadata for all discovered repository skills and effective worker skills.",
        ),
        (
            &mut references,
            "Checked local Markdown references against the pinned tree.",
        ),
        (&mut size, "No discovered repository guidance exceeds 32 KiB."),
    ] {
        if check.evidence.is_empty() {
            check.evidence.push(if check.status == "unverified" {
                "Complete repository discovery was unavailable.".into()
            } else {
                fallback.into()
            });
        }
    }

    vec![guidance, skills, references, budget, size]
}
