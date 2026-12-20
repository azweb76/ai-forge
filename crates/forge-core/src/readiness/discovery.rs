//! Repository-native discovery at the selected working directory.
use super::{ON_DEMAND, STARTUP};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Instruction,
    Override,
    Fallback,
    Rule,
    Skill,
}

pub(super) struct Candidate<'a> {
    pub(super) path: &'a str,
    pub(super) directory: &'a str,
    pub(super) kind: Kind,
    pub(super) mode: &'static str,
    pub(super) bytes: u64,
}

pub(super) fn within(path: &str, parent: &str) -> bool {
    parent.is_empty() || path == parent || path.strip_prefix(parent).is_some_and(|rest| rest.starts_with('/'))
}

pub(super) fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

fn under_config<'a>(path: &'a str, config: &str) -> Option<(&'a str, &'a str)> {
    if let Some(rest) = path.strip_prefix(config) {
        return Some(("", rest));
    }
    let (dir, rest) = path.split_once(&format!("/{config}"))?;
    Some((dir, rest))
}

pub(super) fn candidates<'a>(harness: &str, directory: &str, paths: &'a BTreeMap<String, u64>) -> Vec<Candidate<'a>> {
    let skill_root = match harness {
        "codex" => ".agents/skills/",
        "claude-code" => ".claude/skills/",
        _ => return Vec::new(),
    };
    let mut entries: Vec<_> = paths
        .iter()
        .filter_map(|(path, &bytes)| {
            let (scope, kind) = match path.rsplit('/').next()? {
                "SKILL.md" => {
                    let (scope, rest) = under_config(path, skill_root)?;
                    let (package, _) = rest.rsplit_once('/')?;
                    if package.split('/').any(|part| part.starts_with('.')) {
                        return None;
                    }
                    (scope, Kind::Skill)
                }
                "AGENTS.md" if harness == "codex" => (parent(path), Kind::Instruction),
                "AGENTS.override.md" if harness == "codex" => (parent(path), Kind::Override),
                "AGENTS.md" => {
                    let scope = parent(path);
                    (
                        scope
                            .strip_suffix("/.claude")
                            .unwrap_or(if scope == ".claude" { "" } else { scope }),
                        Kind::Fallback,
                    )
                }
                "CLAUDE.md" if harness == "claude-code" => {
                    let scope = parent(path);
                    (
                        scope
                            .strip_suffix("/.claude")
                            .unwrap_or(if scope == ".claude" { "" } else { scope }),
                        Kind::Instruction,
                    )
                }
                "CLAUDE.local.md" if harness == "claude-code" => (parent(path), Kind::Instruction),
                name if harness == "claude-code" && name.ends_with(".md") => {
                    (under_config(path, ".claude/rules/")?.0, Kind::Rule)
                }
                _ => return None,
            };
            // Files below the task directory can load later. Sibling scopes are irrelevant.
            let mode = if within(directory, scope) {
                STARTUP
            } else if within(scope, directory) {
                ON_DEMAND
            } else {
                return None;
            };
            Some(Candidate {
                path,
                directory: scope,
                kind,
                mode,
                // The reader uses MAX when the tree does not report a size.
                bytes: if bytes == u64::MAX { 0 } else { bytes },
            })
        })
        .collect();
    // Bound the reader and report to the same set, with startup guidance first.
    entries.sort_by_key(|entry| (entry.mode != STARTUP, entry.kind == Kind::Skill, entry.path));
    entries
}

/// The repository reader retrieves only these scoped guidance files and skill manifests.
/// Local reference targets are checked against the tree without fetching their contents.
pub fn wanted_paths(harness: &str, directory: &str, paths: &BTreeMap<String, u64>) -> Vec<String> {
    candidates(harness, directory, paths)
        .into_iter()
        .take(super::MAX_DOCUMENTS + 1)
        .map(|entry| entry.path.into())
        .collect()
}
