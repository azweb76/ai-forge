//! Stages and validates a proposed factory revision before it can be published.

use crate::diagnostics::Report;
use crate::factory_write::{self, Target, WriteError};
use crate::{inspect, loader, validate, yaml};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub(crate) const MAX_DRAFT_BYTES: usize = 512 * 1024;
const MAX_CONTEXT_BYTES: usize = 256 * 1024;

fn io(error: std::io::Error) -> WriteError {
    WriteError::Io(error.to_string())
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Edit {
    pub resource: String,
    pub content: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Proposal {
    pub edits: Vec<Edit>,
}

pub(crate) struct Candidate {
    pub report: Report,
    pub patch: String,
    pub affected_skills: Vec<Value>,
    pub stages: Vec<Value>,
}

pub(crate) fn seed(root: &Path, name: &str) -> Result<(), WriteError> {
    let factory = include_str!("../../../templates/local/factory.yaml").replacen(
        "name: Local starter",
        &format!("name: {}", json!(name)),
        1,
    );
    for (file, source) in [
        ("factory.yaml", factory.as_str()),
        (
            "stages/plan.md",
            include_str!("../../../templates/local/stages/plan.md"),
        ),
        (
            "workers/planner/worker.md",
            include_str!("../../../templates/local/workers/planner/worker.md"),
        ),
    ] {
        factory_write::write_at(root, file, source.as_bytes(), true)?;
    }
    Ok(())
}

/// Hash file names, types and contents. An edit anywhere in the validated tree invalidates review.
pub(crate) fn revision(root: &Path) -> Result<String, WriteError> {
    if !fs::symlink_metadata(root).is_ok_and(|m| m.is_dir()) {
        return Err(WriteError::Conflict("the factory root must be a real directory".into()));
    }
    let mut hash = Sha256::new();
    let mut pending = vec![PathBuf::new()];
    let mut entries = 0;
    let mut bytes = 0u64;
    while let Some(dir) = pending.pop() {
        let mut listed = fs::read_dir(root.join(&dir))
            .map_err(io)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(io)?;
        listed.sort_by_key(|entry| entry.file_name());
        for entry in listed {
            let name = entry.file_name();
            if dir.as_os_str().is_empty() && name == ".git" {
                continue;
            }
            entries += 1;
            if entries > loader::MAX_ENTRIES {
                return Err(WriteError::Conflict("the factory has too many files to draft".into()));
            }
            let path = dir.join(name);
            let meta = entry.path().symlink_metadata().map_err(io)?;
            let name = path.as_os_str().as_encoded_bytes();
            hash.update(name.len().to_le_bytes());
            hash.update(name);
            if meta.is_dir() {
                hash.update(b"d");
                pending.push(path);
            } else if meta.is_file() {
                bytes = bytes.saturating_add(meta.len());
                if bytes > 32 * 1024 * 1024 {
                    return Err(WriteError::Conflict(
                        "the factory exceeds the authoring size limit".into(),
                    ));
                }
                let file = fs::File::open(entry.path()).map_err(io)?;
                let mut contents = Vec::new();
                file.take(meta.len() + 1).read_to_end(&mut contents).map_err(io)?;
                if contents.len() as u64 != meta.len() {
                    return Err(WriteError::Conflict(
                        "the factory changed while reading its revision".into(),
                    ));
                }
                hash.update(b"f");
                hash.update(Sha256::digest(&contents));
            } else if meta.is_symlink() {
                hash.update(b"l");
                let dest = fs::read_link(entry.path()).map_err(io)?;
                let dest = dest.as_os_str().as_encoded_bytes();
                hash.update(dest.len().to_le_bytes());
                hash.update(dest);
            } else {
                return Err(WriteError::Conflict("the factory contains a special file".into()));
            }
        }
    }
    Ok(hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

pub(crate) fn editable_scope(resource: &str) -> bool {
    matches!(factory_write::target(resource), Ok(Target::File(file)) if file.ends_with("/SKILL.md"))
}

pub(crate) fn context(root: &Path) -> Result<Value, WriteError> {
    let checked = validate::check(root);
    let (view, _) = inspect::view(&checked);
    let mut files = BTreeMap::new();
    if let Some(blueprint) = checked.tree.factory_value().and_then(|v| v.get("blueprint")) {
        files.insert("blueprint".to_owned(), json!(blueprint));
    }
    let mut size = serde_json::to_vec(&files).expect("context serializes").len();
    for list in ["workers", "skills", "prompts"] {
        for item in view[list].as_array().into_iter().flatten() {
            let (Some(resource), Some(path)) = (item["resource"].as_str(), item["file"].as_str()) else {
                continue;
            };
            let Ok(source) = loader::read_inside(root, path) else {
                continue;
            };
            let source = if list == "workers" {
                let (_, body) = loader::split_frontmatter(&source).unwrap_or(("", &source));
                let mut fields = frontmatter(&source).unwrap_or_else(|_| json!({}));
                if let Some(fields) = fields.as_object_mut() {
                    fields.retain(|key, _| matches!(key.as_str(), "description" | "workerRole"));
                }
                format!("---\n{fields}\n---\n{body}")
            } else {
                source
            };
            size += source.len() + resource.len();
            if size > MAX_CONTEXT_BYTES {
                return Err(WriteError::Conflict(
                    "the factory's authoring context exceeds 256 KiB".into(),
                ));
            }
            files.insert(resource.to_owned(), json!(source));
        }
    }
    Ok(json!(files))
}

fn frontmatter(text: &str) -> Result<Value, WriteError> {
    let (front, _) = loader::split_frontmatter(text).map_err(WriteError::BadRequest)?;
    let parsed = yaml::parse_document(front)
        .map_err(|e| WriteError::BadRequest(e.into_iter().map(|issue| issue.message).collect::<Vec<_>>().join("; ")))?;
    if !parsed.value.is_object() {
        return Err(WriteError::BadRequest("worker frontmatter must be a mapping".into()));
    }
    Ok(parsed.value)
}

/// Keep operational fields on the existing worker. Model output may set its prompt,
/// description and role. Serialize JSON as a YAML flow mapping supported by the loader.
fn worker_content(previous: Option<&str>, proposed: &str) -> Result<String, WriteError> {
    let editable = frontmatter(proposed)?;
    let (_, body) = loader::split_frontmatter(proposed).expect("checked above");
    let previous = previous.map(|text| text.replace("\r\n", "\n"));
    let previous = previous.as_deref();
    let old_front = previous.map(frontmatter).transpose()?.unwrap_or_else(|| json!({}));
    let mut merged = old_front.clone();
    let fields = merged.as_object_mut().expect("worker frontmatter is a mapping");
    for (field, value) in editable.as_object().expect("worker frontmatter is a mapping") {
        if !matches!(field.as_str(), "description" | "workerRole") {
            return Err(WriteError::BadRequest(format!(
                "AI authoring cannot set worker field `{field}`"
            )));
        }
        fields.insert(field.clone(), value.clone());
    }
    if let Some(previous) = previous {
        let (_, old_body) = loader::split_frontmatter(previous).expect("checked above");
        if old_front == merged {
            return Ok(format!("{}{body}", &previous[..previous.len() - old_body.len()]));
        }
    }
    Ok(format!("---\n{merged}\n---\n{body}"))
}

fn restricted_keys(value: &Value, path: &str, out: &mut BTreeMap<String, Value>) {
    if let Some(mapping) = value.as_object() {
        for (key, value) in mapping {
            let nested = format!("{path}/{}", yaml::escape_pointer(key));
            if key.starts_with("x-") {
                out.insert(nested, value.clone());
            } else if matches!(key.as_str(), "stages" | "gates") {
                for (name, value) in value.as_object().into_iter().flatten() {
                    restricted_keys(value, &format!("{nested}/{}", yaml::escape_pointer(name)), out);
                }
            } else {
                restricted_keys(value, &nested, out);
            }
        }
    } else if let Some(items) = value.as_array() {
        for (index, value) in items.iter().enumerate() {
            restricted_keys(value, &format!("{path}/{index}"), out);
        }
    }
}

pub(crate) fn prepare(
    staged: &Path,
    name: Option<&str>,
    edits: &[Edit],
    scope: Option<&str>,
) -> Result<Candidate, WriteError> {
    let size = edits
        .iter()
        .map(|edit| edit.content.len() + edit.resource.len())
        .sum::<usize>();
    if edits.len() > 48 || size > MAX_DRAFT_BYTES {
        return Err(WriteError::BadRequest(
            "the draft exceeds the authoring edit limits".into(),
        ));
    }
    let mut originals = BTreeMap::new();
    if let Some(name) = name {
        seed(staged, name)?;
        for file in ["factory.yaml", "stages/plan.md", "workers/planner/worker.md"] {
            originals.insert(file.to_owned(), None);
        }
    }
    let mut seen = BTreeSet::new();
    let mut prompts = BTreeSet::new();
    let existing = validate::check(staged);
    let existing_prompts = existing
        .blueprint
        .iter()
        .flat_map(|bp| &bp.stages)
        .filter_map(|stage| match &stage.prompt {
            Some(crate::blueprint::Prompt::File { path, .. }) => loader::resolve_inside(staged, path).ok(),
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    let mut skills = Vec::new();
    for edit in edits {
        let resource = edit.resource.as_str();
        let target = factory_write::target(resource).map_err(WriteError::BadRequest)?;
        let file = target.file();
        if !seen.insert(file.to_owned()) || edit.content.contains('\0') || scope.is_some_and(|scope| scope != resource)
        {
            return Err(WriteError::BadRequest(format!(
                "invalid or duplicate edit for `{resource}`"
            )));
        }
        let current = factory_write::read_current(staged, file)?
            .map(String::from_utf8)
            .transpose()
            .map_err(|_| WriteError::Conflict(format!("`{file}` is not UTF-8")))?;
        let content = match target {
            Target::Blueprint => {
                let previous = current
                    .as_deref()
                    .ok_or_else(|| WriteError::BadRequest("factory.yaml is missing".into()))?;
                let next = factory_write::splice_blueprint(previous, &edit.content).map_err(WriteError::BadRequest)?;
                let parse = |source| {
                    let mut doc = yaml::parse_document(source).map_err(|errors| {
                        WriteError::BadRequest(
                            errors
                                .into_iter()
                                .map(|issue| issue.message)
                                .collect::<Vec<_>>()
                                .join("; "),
                        )
                    })?;
                    let blueprint = doc
                        .value
                        .as_object_mut()
                        .ok_or_else(|| WriteError::BadRequest("factory.yaml must be a mapping".into()))?
                        .remove("blueprint")
                        .unwrap_or(Value::Null);
                    let mut extensions = BTreeMap::new();
                    restricted_keys(&blueprint, "", &mut extensions);
                    Ok::<_, WriteError>((doc.value, extensions))
                };
                if parse(previous)? != parse(&next)? {
                    return Err(WriteError::BadRequest(
                        "AI authoring cannot change factory settings or blueprint extensions".into(),
                    ));
                }
                next
            }
            Target::File(_) if file.ends_with("/worker.md") && resource.starts_with("workers/") => {
                worker_content(current.as_deref(), &edit.content)?
            }
            Target::File(_) if editable_scope(resource) => {
                skills.push(resource);
                edit.content.clone()
            }
            Target::File(_) if resource.starts_with("prompts/") => {
                if current.is_some() && !existing_prompts.contains(file) {
                    return Err(WriteError::BadRequest(format!(
                        "`{file}` exists outside the current stage prompts"
                    )));
                }
                prompts.insert(resource);
                edit.content.clone()
            }
            Target::File(_) => {
                return Err(WriteError::BadRequest(format!(
                    "AI authoring cannot change `{resource}`"
                )));
            }
        };
        factory_write::write_at(staged, file, content.as_bytes(), true)?;
        originals.entry(file.to_owned()).or_insert(current);
    }

    let checked = validate::check(staged);
    let (view, _) = inspect::view(&checked);
    if checked.report.valid {
        for (resources, key) in [
            (prompts.into_iter().collect::<Vec<_>>(), "prompts"),
            (skills.clone(), "skills"),
        ] {
            for resource in resources {
                if !view[key]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|item| item["resource"] == resource)
                {
                    return Err(WriteError::BadRequest(format!(
                        "`{resource}` is not referenced by a stage or attached to a factory worker"
                    )));
                }
            }
        }
    }
    let snapshot = checked
        .report
        .valid
        .then(|| crate::snapshot::Snapshot::take(&checked))
        .transpose();
    if let Err(message) = snapshot {
        return Err(WriteError::Conflict(message));
    }
    let affected_skills = view["skills"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| {
            item["resource"]
                .as_str()
                .is_some_and(|resource| skills.contains(&resource))
        })
        .map(|item| {
            let name = item["name"]
                .as_str()
                .or_else(|| item["id"].as_str())
                .unwrap_or_default();
            let scope = item["worker"].as_str();
            let workers = checked
                .tree
                .workers
                .iter()
                .filter(|worker| {
                    scope.map_or_else(
                        || {
                            !checked.tree.skills.iter().any(|skill| {
                                skill.name == name && skill.scope == loader::SkillScope::Worker(worker.id.clone())
                            })
                        },
                        |scope| worker.id == scope,
                    )
                })
                .map(|worker| &worker.id)
                .collect::<Vec<_>>();
            json!({ "resource": item["resource"], "workers": workers })
        })
        .collect();
    let mut patch = String::new();
    for (file, old) in originals {
        let next = fs::read_to_string(staged.join(&file)).map_err(io)?;
        if old.as_deref() != Some(&next) {
            append_diff(&mut patch, &file, old.as_deref(), &next);
        }
    }
    let stages = view["stages"].as_array().cloned().unwrap_or_default();
    Ok(Candidate {
        report: checked.report,
        patch,
        affected_skills,
        stages,
    })
}

fn append_diff(out: &mut String, file: &str, old: Option<&str>, next: &str) {
    use std::fmt::Write;
    let previous = if old.is_some() {
        format!("a/{file}")
    } else {
        "/dev/null".into()
    };
    let old_line_count = old.unwrap_or_default().lines().count();
    let new_line_count = next.lines().count();
    let old_start = usize::from(old_line_count > 0);
    let new_start = usize::from(new_line_count > 0);
    let _ = writeln!(out, "diff --git a/{file} b/{file}");
    if old.is_none() {
        out.push_str("new file mode 100644\n");
    }
    let _ = writeln!(out, "--- {previous}\n+++ b/{file}");
    if old_line_count == 0 && new_line_count == 0 {
        return;
    }
    let _ = writeln!(out, "@@ -{old_start},{old_line_count} +{new_start},{new_line_count} @@");
    for (prefix, text) in [('-', old.unwrap_or_default()), ('+', next)] {
        for line in text.split_inclusive('\n') {
            out.push(prefix);
            out.push_str(line);
            if !line.ends_with('\n') {
                out.push_str("\n\\ No newline at end of file\n");
            }
        }
    }
}

pub(crate) fn managed(root: &Path, db: &Path, id: &str) -> bool {
    cfg!(any(target_os = "linux", target_os = "macos"))
        && root == crate::factories::managed_root(db).join(id)
        && fs::symlink_metadata(root.join(".git")).is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound)
}

/// The staged copy starts out writable so edits can add files under existing directories.
/// Restore each original mode before publishing it.
pub(crate) fn preserve_directory_permissions(original: &Path, staged: &Path) -> Result<(), WriteError> {
    for entry in fs::read_dir(original).map_err(io)? {
        let entry = entry.map_err(io)?;
        if entry.file_type().map_err(io)?.is_dir() {
            preserve_directory_permissions(&entry.path(), &staged.join(entry.file_name()))?;
        }
    }
    fs::set_permissions(staged, original.symlink_metadata().map_err(io)?.permissions()).map_err(io)
}

pub(crate) fn publish_directory(source: &Path, destination: &Path, replace: bool) -> Result<(), WriteError> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        let source = std::ffi::CString::new(source.as_os_str().as_encoded_bytes())
            .map_err(|_| WriteError::BadRequest("invalid draft path".into()))?;
        let destination = std::ffi::CString::new(destination.as_os_str().as_encoded_bytes())
            .map_err(|_| WriteError::BadRequest("invalid factory path".into()))?;
        // Both C strings live through the call. Exchange the directory entries together on
        // update, or require a vacant destination on creation.
        #[cfg(target_os = "macos")]
        let result = unsafe {
            let flags = if replace { libc::RENAME_SWAP } else { libc::RENAME_EXCL };
            libc::renamex_np(source.as_ptr(), destination.as_ptr(), flags)
        };
        #[cfg(target_os = "linux")]
        let result = unsafe {
            let flags = if replace {
                libc::RENAME_EXCHANGE
            } else {
                libc::RENAME_NOREPLACE
            };
            libc::renameat2(
                libc::AT_FDCWD,
                source.as_ptr(),
                libc::AT_FDCWD,
                destination.as_ptr(),
                flags,
            )
        };
        if result == 0 {
            return Ok(());
        }
        let error = std::io::Error::last_os_error();
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            return Err(WriteError::Conflict("the factory directory already exists".into()));
        }
        Err(io(error))
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        if replace {
            return Err(WriteError::Conflict(
                "this platform supports exporting factory patches".into(),
            ));
        }
        fs::rename(source, destination).map_err(io)
    }
}
