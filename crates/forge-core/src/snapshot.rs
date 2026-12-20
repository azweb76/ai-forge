//! The copy of a factory tree that a run reads.
//!
//! `createRun` takes a snapshot once; a later edit to the factory files does not change a run in
//! progress. A snapshot holds only what runs need: `factory.yaml`, each worker's frontmatter and
//! prompt, the stage prompt files, every skill's `SKILL.md`, every runner file, and every scorer
//! file, so a run is scored by the scorers it started with.

use crate::blueprint::{Blueprint, Prompt};
use crate::loader::{self, SkillScope};
use crate::validate::Checked;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Worker {
    pub front: Value,
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    /// `factory` or `worker`.
    pub scope: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub content: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub references: BTreeMap<String, String>,
}

/// A `scorers/<slug>.md` file as the run started with it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScorerFile {
    pub file: String,
    pub front: Value,
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snapshot {
    pub factory: Value,
    pub workers: BTreeMap<String, Worker>,
    /// Stage prompt files by path.
    pub prompts: BTreeMap<String, String>,
    pub skills: Vec<Skill>,
    /// `runners/<name>.yaml` by name, so a session is placed by the runner file its run started
    /// with.
    #[serde(default)]
    pub runners: BTreeMap<String, Value>,
    /// Scorer files by slug. Left out when there are none, so a snapshot without scorers keeps
    /// the hash it had before scorers were kept.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub scorers: BTreeMap<String, ScorerFile>,
}

impl Snapshot {
    /// Builds a snapshot from a checked tree. Fails when a file the run needs cannot be read.
    pub fn take(checked: &Checked) -> Result<Snapshot, String> {
        let tree = &checked.tree;
        let factory = tree.factory_value().cloned().ok_or("factory.yaml did not parse")?;
        let mut workers = BTreeMap::new();
        for w in &tree.workers {
            let md = w.data.as_ref().ok_or_else(|| format!("{} did not parse", w.file))?;
            workers.insert(
                w.id.clone(),
                Worker {
                    front: md.front.value.clone(),
                    body: md.body.clone(),
                },
            );
        }
        let mut prompts = BTreeMap::new();
        if let Some(bp) = &checked.blueprint {
            for s in &bp.stages {
                if let Some(Prompt::File { path, .. }) = &s.prompt {
                    let text = loader::read_inside(&tree.root, path)?;
                    prompts.insert(path.clone(), text);
                }
            }
        }
        let mut skills = Vec::new();
        let catalog = factory
            .pointer("/x-forge/context/skillCatalog")
            .and_then(Value::as_bool)
            == Some(true);
        for s in &tree.skills {
            let content = loader::read_inside(&tree.root, &s.file)?;
            let (scope, worker) = match &s.scope {
                SkillScope::Factory => ("factory".to_string(), None),
                SkillScope::Worker(w) => ("worker".to_string(), Some(w.clone())),
            };
            skills.push(Skill {
                name: s.name.clone(),
                scope,
                worker,
                description: s
                    .front
                    .as_ref()
                    .and_then(|f| f.get("description"))
                    .and_then(Value::as_str)
                    .map(str::to_string),
                content,
                references: if catalog {
                    skill_references(&tree.root, &s.file)?
                } else {
                    BTreeMap::new()
                },
            });
        }
        let mut runners = BTreeMap::new();
        for r in &tree.runners {
            let doc = r.data.as_ref().ok_or_else(|| format!("{} did not parse", r.file))?;
            runners.insert(r.id.clone(), doc.value.clone());
        }
        let mut scorers = BTreeMap::new();
        for sc in &tree.scorers {
            let Some(md) = &sc.data else { continue };
            scorers.insert(
                sc.id.clone(),
                ScorerFile {
                    file: sc.file.clone(),
                    front: md.front.value.clone(),
                    body: md.body.clone(),
                },
            );
        }
        Ok(Snapshot {
            factory,
            workers,
            prompts,
            skills,
            runners,
            scorers,
        })
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("snapshot serialises")
    }

    /// SHA-256 of the serialised snapshot. Map order is file order, so the hash is stable.
    pub fn hash(json: &str) -> String {
        Sha256::digest(json.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    pub fn blueprint(&self) -> Option<Blueprint> {
        Blueprint::read(&self.factory)
    }

    /// The blueprint, or, for a factory without one, the foreman alone (spec §5.8: without a
    /// blueprint the foreman drives the task on its own). `None` when there is neither.
    pub fn plan(&self) -> Option<Blueprint> {
        self.blueprint()
            .or_else(|| self.foreman().map(|f| Blueprint::foreman_only(&f)))
    }

    /// The one worker whose `workerRole` is `foreman`.
    pub fn foreman(&self) -> Option<String> {
        let mut it = self
            .workers
            .iter()
            .filter(|(_, w)| w.front.get("workerRole").and_then(Value::as_str) == Some("foreman"));
        match (it.next(), it.next()) {
            (Some((name, _)), None) => Some(name.clone()),
            _ => None,
        }
    }

    /// A worker's skills: factory skills, with a worker skill of the same name in its place.
    pub fn skills_for(&self, worker: &str) -> Vec<&Skill> {
        let own: Vec<&Skill> = self
            .skills
            .iter()
            .filter(|s| s.scope == "worker" && s.worker.as_deref() == Some(worker))
            .collect();
        let mut out: Vec<&Skill> = self
            .skills
            .iter()
            .filter(|s| s.scope == "factory" && !own.iter().any(|o| o.name == s.name))
            .collect();
        out.extend(own);
        out
    }

    /// The text of a stage's prompt.
    pub fn stage_prompt(&self, stage_node: &Value) -> Option<String> {
        match stage_node.get("prompt")? {
            Value::String(s) => Some(s.clone()),
            Value::Object(o) => {
                let path = o.get("file")?.as_str()?;
                let rel = normalise(path);
                self.prompts.get(path).or_else(|| self.prompts.get(&rel)).cloned()
            }
            _ => None,
        }
    }
}

/// Freezes regular Markdown files under a skill's own references directory.
fn skill_references(root: &Path, skill: &str) -> Result<BTreeMap<String, String>, String> {
    const MAX_ENTRIES: usize = 256;
    const MAX_DEPTH: usize = 8;
    const MAX_BYTES: usize = 256 * 1024;
    let skill = loader::resolve_inside(root, skill)?;
    let parent = Path::new(&skill).parent().expect("skill file has a parent");
    let dir = parent.join("references");
    match fs::symlink_metadata(root.join(&dir)) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return Ok(BTreeMap::new()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(e) => return Err(format!("{}: {e}", dir.display())),
    }
    let mut files = BTreeMap::new();
    let mut todo = vec![(dir, 0)];
    let mut entries = 0;
    let mut bytes = 0;
    while let Some((dir, depth)) = todo.pop() {
        let entries_in_dir = fs::read_dir(root.join(&dir)).map_err(|e| format!("{}: {e}", dir.display()))?;
        for entry in entries_in_dir {
            entries += 1;
            if entries > MAX_ENTRIES || depth > MAX_DEPTH {
                return Err(format!(
                    "{skill}: references exceed {MAX_ENTRIES} entries or {MAX_DEPTH} levels"
                ));
            }
            let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
            let file_type = entry
                .file_type()
                .map_err(|e| format!("{}: {e}", entry.path().display()))?;
            let rel = dir.join(entry.file_name());
            if file_type.is_dir() {
                todo.push((rel, depth + 1));
            } else if file_type.is_file()
                && rel
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
            {
                let key = rel
                    .strip_prefix(parent)
                    .expect("reference belongs to this skill")
                    .components()
                    .map(|part| part.as_os_str().to_str().filter(|part| !part.contains(['\\', ':'])))
                    .collect::<Option<Vec<_>>>()
                    .ok_or_else(|| format!("{}: invalid reference path", rel.display()))?
                    .join("/");
                let path = rel
                    .to_str()
                    .ok_or_else(|| format!("{}: path is not UTF-8", rel.display()))?;
                let len = entry.metadata().map_err(|e| format!("{path}: {e}"))?.len();
                if len > (MAX_BYTES - bytes) as u64 {
                    return Err(format!("{skill}: references exceed {MAX_BYTES} bytes"));
                }
                let content = loader::read_inside(root, path)?;
                bytes += content.len();
                if bytes > MAX_BYTES {
                    return Err(format!("{skill}: references exceed {MAX_BYTES} bytes"));
                }
                files.insert(key, content);
            }
        }
    }
    Ok(files)
}

fn normalise(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for p in path.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

/// The git commit of the factory directory, when it is a git checkout with no uncommitted
/// changes under it. A dirty tree reports the commit with a `-dirty` suffix.
pub fn git_commit(root: &Path) -> Option<String> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["rev-parse", "HEAD"])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let commit = String::from_utf8(out.stdout).ok()?.trim().to_string();
    let dirty = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["status", "--porcelain", "--", "."])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()
        .is_some_and(|o| o.status.success() && !o.stdout.is_empty());
    Some(if dirty { format!("{commit}-dirty") } else { commit })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skill_references_freeze_only_markdown_under_the_skill() {
        let root = tempfile::tempdir().unwrap();
        let skill = root.path().join("skills/review");
        fs::create_dir_all(skill.join("references/nested")).unwrap();
        fs::write(skill.join("SKILL.md"), "# Review").unwrap();
        fs::write(skill.join("references/nested/rules.md"), "frozen rules").unwrap();
        fs::write(skill.join("references/helper.sh"), "shell script").unwrap();
        fs::write(skill.join("another.md"), "outside references").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(skill.join("another.md"), skill.join("references/link.md")).unwrap();
        let files = skill_references(root.path(), "skills/review/SKILL.md").unwrap();
        fs::write(skill.join("references/nested/rules.md"), "updated rules").unwrap();
        assert_eq!(
            files,
            BTreeMap::from([("references/nested/rules.md".into(), "frozen rules".into())])
        );
    }
}
