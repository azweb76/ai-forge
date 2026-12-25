//! `putFactoryResource` (phase 4): replaces one spec file under `FORGE_FACTORY`.
//!
//! A resource names a spec kind and id, never a raw path. The new text is validated with the rest
//! of the tree in a staged copy, so the real tree only ever holds a file that passed. The write is
//! a temporary file in the same directory, then a rename. `blueprint` is the `blueprint` key of
//! `factory.yaml`: its text replaces that key's block and the rest of the file is kept byte for
//! byte.

use crate::diagnostics::{Diagnostic, Report, Severity};
use crate::loader::{self, MAX_ENTRIES, MAX_FILE_BYTES};
use crate::validate;
use crate::yaml;
use rand::Rng;
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Folders that hold spec kinds. A stage prompt may not live in one of them.
const SPEC_FOLDERS: [&str; 8] = [
    "workers",
    "skills",
    "automations",
    "runners",
    "webhooks",
    "scorers",
    "benchmarks",
    "prompts",
];

/// Where a resource lives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A whole spec file, relative to the factory root.
    File(String),
    /// The `blueprint` key of `factory.yaml`.
    Blueprint,
}

impl Target {
    pub fn file(&self) -> &str {
        match self {
            Target::File(f) => f,
            Target::Blueprint => "factory.yaml",
        }
    }
}

/// One name segment: letters, digits, `.`, `_` and `-`, not starting with `.`.
fn segment_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && !s.starts_with('.')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// Maps a resource name, as `getFactory` lists it, to its file.
pub fn target(resource: &str) -> Result<Target, String> {
    let parts: Vec<&str> = resource.split('/').collect();
    let bad = || {
        format!(
            "`{resource}` is not a resource; use a name that getFactory lists, such as `factory`, `blueprint`, `workers/<name>` or `prompts/stages/<name>.md`"
        )
    };
    if resource.len() > 512 || parts.iter().any(|p| !segment_ok(p)) {
        return Err(bad());
    }
    let file = match parts.as_slice() {
        ["factory"] => "factory.yaml".to_string(),
        ["blueprint"] => return Ok(Target::Blueprint),
        ["workers", w] => format!("workers/{w}/worker.md"),
        ["workers", w, "skills", rest @ ..] if !rest.is_empty() => {
            format!("workers/{w}/skills/{}/SKILL.md", rest.join("/"))
        }
        ["skills", rest @ ..] if !rest.is_empty() => format!("skills/{}/SKILL.md", rest.join("/")),
        ["automations", a] => format!("automations/{a}/automation.md"),
        ["runners", r] => format!("runners/{r}.yaml"),
        ["webhooks", h] => format!("webhooks/{h}.yaml"),
        ["scorers", s] => format!("scorers/{s}/scorer.md"),
        ["benchmarks", s] => format!("benchmarks/{s}/suite.yaml"),
        ["benchmarks", s, "tasks", t] => format!("benchmarks/{s}/tasks/{t}.yaml"),
        ["prompts", rest @ ..] if !rest.is_empty() => {
            if !rest.last().is_some_and(|l| l.ends_with(".md")) {
                return Err(format!("`{resource}`: a stage prompt is a `.md` file"));
            }
            if rest.len() > 1 && SPEC_FOLDERS.contains(&rest[0]) || rest == ["factory.yaml"] {
                return Err(format!(
                    "`{resource}`: a stage prompt cannot live in `{}/`, which holds another kind of resource",
                    rest[0]
                ));
            }
            rest.join("/")
        }
        _ => return Err(bad()),
    };
    Ok(Target::File(file))
}

/// Why a write did not happen.
#[derive(Debug)]
pub enum WriteError {
    /// 400: the resource or body is malformed.
    BadRequest(String),
    /// 412: the file is not the version the client read. Carries the current entity tag and text.
    Precondition {
        message: String,
        current: Option<(String, String)>,
    },
    /// 428: neither `If-Match` nor `If-None-Match: *` was sent.
    PreconditionRequired(String),
    /// 422: the tree would gain errors. Carries the whole report of the staged tree.
    Invalid { message: String, report: Report },
    /// 409: the path cannot be written, such as one that goes through a symlink.
    Conflict(String),
    /// 404: there is no file to delete.
    NotFound(String),
    /// 500.
    Io(String),
}

/// What the client sent as preconditions.
#[derive(Debug, Clone, Default)]
pub struct Preconditions {
    /// `If-Match`, as sent.
    pub if_match: Option<String>,
    /// `If-None-Match`, as sent.
    pub if_none_match: Option<String>,
}

/// A completed write.
#[derive(Debug, Clone)]
pub struct Written {
    pub resource: String,
    pub file: String,
    pub etag: String,
    pub created: bool,
    pub report: Report,
}

fn io(e: impl std::fmt::Display) -> WriteError {
    WriteError::Io(e.to_string())
}

/// Reads the file at `rel` without following symlinks. `None` when it does not exist.
pub(crate) fn read_current(root: &Path, rel: &str) -> Result<Option<Vec<u8>>, WriteError> {
    let mut at = root.to_path_buf();
    let parts: Vec<&str> = rel.split('/').collect();
    for (i, part) in parts.iter().enumerate() {
        at.push(part);
        let meta = match fs::symlink_metadata(&at) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(io(e)),
        };
        if meta.file_type().is_symlink() {
            return Err(WriteError::Conflict(format!(
                "{rel} goes through a symlink, which Forge does not follow or write through"
            )));
        }
        let last = i + 1 == parts.len();
        if last && !meta.is_file() {
            return Err(WriteError::Conflict(format!("{rel} exists and is not a regular file")));
        }
        if !last && !meta.is_dir() {
            return Err(WriteError::Conflict(format!(
                "{} is not a directory",
                parts[..=i].join("/")
            )));
        }
    }
    if fs::symlink_metadata(&at).map(|m| m.len()).unwrap_or(0) > MAX_FILE_BYTES {
        return Err(WriteError::Conflict(format!(
            "{rel} is larger than {MAX_FILE_BYTES} bytes; edit it outside the console"
        )));
    }
    fs::read(&at).map(Some).map_err(io)
}

/// Whether a list of entity tags from `If-Match` or `If-None-Match` names `etag`.
fn names(list: &str, etag: &str) -> bool {
    list.split(',').map(str::trim).any(|t| t == "*" || t == etag)
}

fn check_preconditions(rel: &str, pre: &Preconditions, current: Option<&[u8]>) -> Result<(), WriteError> {
    let stale = |message: String| WriteError::Precondition {
        message,
        current: current.map(|b| (loader::etag(b), String::from_utf8_lossy(b).into_owned())),
    };
    match (&pre.if_match, &pre.if_none_match, current) {
        (Some(m), _, Some(bytes)) => {
            if !names(m, &loader::etag(bytes)) {
                return Err(stale(format!(
                    "{rel} changed since it was read; its entity tag is now {}",
                    loader::etag(bytes)
                )));
            }
        }
        (Some(_), _, None) => {
            return Err(stale(format!(
                "{rel} does not exist; send If-None-Match: * to create it"
            )));
        }
        (None, Some(n), current) => {
            if n.trim() != "*" {
                return Err(WriteError::PreconditionRequired(
                    "If-None-Match takes only `*`, to create a file that does not exist yet".into(),
                ));
            }
            if current.is_some() {
                return Err(stale(format!(
                    "{rel} already exists; send If-Match with its entity tag to replace it"
                )));
            }
        }
        (None, None, _) => {
            return Err(WriteError::PreconditionRequired(
                "send If-Match with the entity tag getFactory listed, or If-None-Match: * to create a new file".into(),
            ));
        }
    }
    Ok(())
}

/// The first line index of each top-level `key:` in a YAML mapping, by key.
fn top_level_key(lines: &[&str], key: &str) -> Option<usize> {
    lines.iter().position(|l| {
        l.strip_prefix(key)
            .is_some_and(|rest| rest.trim_start_matches([' ', '\t']).starts_with(':'))
    })
}

/// Replaces the `blueprint` block of `factory.yaml` with `blueprint`, a YAML mapping. Every other
/// line stays as it was.
pub fn splice_blueprint(factory: &str, blueprint: &str) -> Result<String, String> {
    let parsed = yaml::parse_document(blueprint).map_err(|e| {
        format!(
            "the blueprint is not YAML: {}",
            e.first().map(|e| e.message.as_str()).unwrap_or("")
        )
    })?;
    if !parsed.value.is_object() {
        return Err("the blueprint must be a YAML mapping, such as `worker: foreman` and `stages:`".into());
    }
    let factory = loader::normalize(factory);
    let lines: Vec<&str> = factory.split_inclusive('\n').collect();
    let block: Vec<String> = loader::normalize(blueprint)
        .lines()
        .map(|l| {
            if l.trim().is_empty() {
                "\n".to_string()
            } else {
                format!("  {l}\n")
            }
        })
        .collect();
    let mut out = String::new();
    match top_level_key(&lines, "blueprint") {
        Some(start) => {
            // The block runs until the next line that starts in column 0 and is not blank.
            let mut end = start + 1;
            while end < lines.len() {
                let l = lines[end];
                let blank = l.trim().is_empty();
                if !blank && !l.starts_with([' ', '\t']) {
                    break;
                }
                end += 1;
            }
            // Blank lines before the next key stay with it.
            let mut keep = end;
            while keep > start + 1 && lines[keep - 1].trim().is_empty() {
                keep -= 1;
            }
            for l in &lines[..start] {
                out.push_str(l);
            }
            out.push_str("blueprint:\n");
            out.extend(block);
            for l in &lines[keep..] {
                out.push_str(l);
            }
        }
        None => {
            out.push_str(&factory);
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str("blueprint:\n");
            out.extend(block);
        }
    }
    // The result must parse, and its blueprint must be exactly the one sent.
    let doc = yaml::parse_document(&out).map_err(|_| {
        "the blueprint could not be placed in factory.yaml; check that it is indented consistently".to_string()
    })?;
    if doc.value.get("blueprint") != Some(&parsed.value) {
        return Err("the blueprint could not be placed in factory.yaml without changing it".into());
    }
    Ok(out)
}

/// A unique name for a temporary file or directory.
fn unique(prefix: &str) -> String {
    format!("{prefix}{:016x}", rand::rng().next_u64())
}

/// A copy of the tree for validation: files are hard-linked where possible, symlinks are recreated
/// as symlinks so the loader still refuses them, and `.git` is skipped.
struct Staged {
    dir: PathBuf,
}

impl Drop for Staged {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn stage(root: &Path) -> Result<Staged, WriteError> {
    let staged = Staged {
        dir: std::env::temp_dir().join(unique("forge-stage-")),
    };
    fs::create_dir_all(&staged.dir).map_err(io)?;
    copy_for_validation(root, &staged.dir, true)?;
    Ok(staged)
}

pub(crate) fn copy_for_validation(root: &Path, destination: &Path, skip_git: bool) -> Result<(), WriteError> {
    let mut entries = 0usize;
    let mut stack = vec![PathBuf::new()];
    while let Some(rel) = stack.pop() {
        for e in fs::read_dir(root.join(&rel)).map_err(io)? {
            let e = e.map_err(io)?;
            entries += 1;
            if entries > MAX_ENTRIES * 4 {
                return Err(WriteError::Conflict(
                    "FORGE_FACTORY has too many files to stage a validation copy".into(),
                ));
            }
            let name = e.file_name();
            if skip_git && name == ".git" {
                continue;
            }
            let from = e.path();
            let r = rel.join(&name);
            let to = destination.join(&r);
            let ft = e.file_type().map_err(io)?;
            if ft.is_dir() {
                fs::create_dir(&to).map_err(io)?;
                stack.push(r);
            } else if ft.is_symlink() {
                #[cfg(unix)]
                std::os::unix::fs::symlink(fs::read_link(&from).map_err(io)?, &to).map_err(io)?;
            } else if ft.is_file() && fs::hard_link(&from, &to).is_err() {
                fs::copy(&from, &to).map_err(io)?;
            }
        }
    }
    Ok(())
}

/// Writes `bytes` at `rel` under `root`, creating directories. With `atomic`, through a
/// temporary file in the same directory and a rename.
pub(crate) fn write_at(root: &Path, rel: &str, bytes: &[u8], atomic: bool) -> Result<(), WriteError> {
    let path = root.join(rel);
    let dir = path.parent().expect("a file under the root");
    // Directories are created one by one so none of them is a symlink.
    let mut at = root.to_path_buf();
    let parts: Vec<&str> = rel.split('/').collect();
    for part in &parts[..parts.len() - 1] {
        at.push(part);
        match fs::symlink_metadata(&at) {
            Ok(m) if m.is_dir() && !m.file_type().is_symlink() => {}
            Ok(_) => {
                return Err(WriteError::Conflict(format!("{} is not a directory", at.display())));
            }
            Err(_) => fs::create_dir(&at).map_err(io)?,
        }
    }
    if !atomic {
        let _ = fs::remove_file(&path);
        return fs::write(&path, bytes).map_err(io);
    }
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    // A dot-file, so the loader never reads it.
    let tmp = dir.join(unique(&format!(".{name}.forge-")));
    let result = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        #[cfg(unix)]
        if let Ok(m) = fs::metadata(&path) {
            fs::set_permissions(&tmp, m.permissions())?;
        }
        fs::rename(&tmp, &path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.map_err(io)
}

/// An error, compared without its position, so an edit above it does not make it new.
fn error_key(d: &Diagnostic) -> (String, String, String, String) {
    (d.rule.clone(), d.file.clone(), d.pointer.clone(), d.message.clone())
}

/// Errors in `after` that `before` does not have.
fn new_errors(before: &Report, after: &Report) -> Vec<Diagnostic> {
    let old: BTreeSet<_> = before
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .map(error_key)
        .collect();
    after
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error && !old.contains(&error_key(d)))
        .cloned()
        .collect()
}

/// Some missing dependencies normally warn so partial trees can still be built. When the
/// factory edit removes an existing dependency, those same references must block the write.
fn protect_removed_dependencies(before: &validate::Checked, after: &mut validate::Checked) {
    fn names(factory: &Value) -> BTreeSet<String> {
        factory["secrets"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect()
    }
    let (Some(previous), Some(current)) = (before.tree.factory_value(), after.tree.factory_value()) else {
        return;
    };
    let removed_secrets: BTreeSet<_> = names(previous)
        .difference(&names(current))
        .map(|name| validate::missing_secret_message(name))
        .collect();
    if removed_secrets.is_empty() {
        return;
    }
    let mut diagnostics = std::mem::take(&mut after.report.diagnostics);
    for diagnostic in &mut diagnostics {
        if diagnostic.rule == "secret-not-allowlisted" && removed_secrets.contains(&diagnostic.message) {
            diagnostic.severity = Severity::Error;
        }
    }
    after.report = Report::from_diagnostics(diagnostics);
}

/// Validates the tree with `content` in place of `resource` and writes it. The caller holds the
/// server's factory-write lock, so two writes never interleave.
pub fn put(root: &Path, resource: &str, content: &str, pre: &Preconditions) -> Result<Written, WriteError> {
    let target = target(resource).map_err(WriteError::BadRequest)?;
    if content.len() as u64 > MAX_FILE_BYTES {
        return Err(WriteError::BadRequest(format!(
            "the content is larger than {MAX_FILE_BYTES} bytes"
        )));
    }
    if content.contains('\0') {
        return Err(WriteError::BadRequest("the content contains a NUL character".into()));
    }
    let rel = target.file().to_string();
    let current = read_current(root, &rel)?;
    check_preconditions(&rel, pre, current.as_deref())?;
    let new_text = match &target {
        Target::File(_) => content.to_string(),
        Target::Blueprint => {
            let factory = String::from_utf8(current.clone().unwrap_or_default())
                .map_err(|_| WriteError::Conflict("factory.yaml is not UTF-8".into()))?;
            splice_blueprint(&factory, content).map_err(|m| WriteError::Invalid {
                message: m,
                report: Report::from_diagnostics(Vec::new()),
            })?
        }
    };

    let before = validate::check(root);
    let staged = stage(root)?;
    write_at(&staged.dir, &rel, new_text.as_bytes(), false)?;
    let mut after = validate::check(&staged.dir);
    drop(staged);
    if resource == "factory" {
        protect_removed_dependencies(&before, &mut after);
    }
    let after = after.report;
    let added = new_errors(&before.report, &after);
    if !added.is_empty() {
        let first = &added[0];
        return Err(WriteError::Invalid {
            message: format!(
                "the factory would have {} new error(s), so {rel} was not written; the first is {} in {}: {}",
                added.len(),
                first.rule,
                if first.file.is_empty() {
                    "the tree"
                } else {
                    first.file.as_str()
                },
                first.message
            ),
            report: after,
        });
    }

    // Check again just before the rename, in case an editor saved the file meanwhile.
    let now = read_current(root, &rel)?;
    if now != current {
        return Err(WriteError::Precondition {
            message: format!("{rel} changed while the new version was being validated"),
            current: now.map(|b| (loader::etag(&b), String::from_utf8_lossy(&b).into_owned())),
        });
    }
    write_at(root, &rel, new_text.as_bytes(), true)?;
    Ok(Written {
        resource: resource.to_string(),
        etag: loader::etag(new_text.as_bytes()),
        file: rel,
        created: current.is_none(),
        report: after,
    })
}

/// What a delete removed.
#[derive(Debug, Clone)]
pub struct Deleted {
    pub resource: String,
    pub file: String,
    pub report: Report,
}

/// Removes `rel` under `root` and then each directory above it, up to its kind's folder, that
/// the removal left empty.
fn remove_at(root: &Path, rel: &str) -> Result<(), WriteError> {
    fs::remove_file(root.join(rel)).map_err(io)?;
    let parts: Vec<&str> = rel.split('/').collect();
    for depth in (2..parts.len()).rev() {
        let dir = root.join(parts[..depth].join("/"));
        if fs::read_dir(&dir).map(|mut d| d.next().is_none()).unwrap_or(false) {
            let _ = fs::remove_dir(&dir);
        } else {
            break;
        }
    }
    Ok(())
}

/// Deletes the spec file of `resource` after validating the tree without it. `If-Match` is
/// required. `factory` and `blueprint` cannot be deleted. The caller holds the server's
/// factory-write lock.
pub fn delete(root: &Path, resource: &str, if_match: Option<&str>) -> Result<Deleted, WriteError> {
    let target = target(resource).map_err(WriteError::BadRequest)?;
    let rel = match &target {
        Target::Blueprint => {
            return Err(WriteError::BadRequest(
                "the blueprint is part of factory.yaml; edit it instead of deleting it".into(),
            ));
        }
        Target::File(f) if f == "factory.yaml" => {
            return Err(WriteError::BadRequest(
                "factory.yaml cannot be deleted; remove the factory instead".into(),
            ));
        }
        Target::File(f) => f.clone(),
    };
    let current = read_current(root, &rel)?;
    let Some(bytes) = current.clone() else {
        return Err(WriteError::NotFound(format!("{rel} does not exist")));
    };
    let Some(m) = if_match else {
        return Err(WriteError::PreconditionRequired(
            "send If-Match with the entity tag getFactory listed".into(),
        ));
    };
    if !names(m, &loader::etag(&bytes)) {
        return Err(WriteError::Precondition {
            message: format!(
                "{rel} changed since it was read; its entity tag is now {}",
                loader::etag(&bytes)
            ),
            current: Some((loader::etag(&bytes), String::from_utf8_lossy(&bytes).into_owned())),
        });
    }
    let before = validate::check(root).report;
    let staged = stage(root)?;
    remove_at(&staged.dir, &rel)?;
    let after = validate::check(&staged.dir).report;
    drop(staged);
    let added = new_errors(&before, &after);
    if !added.is_empty() {
        let first = &added[0];
        return Err(WriteError::Invalid {
            message: format!(
                "deleting {rel} would give the factory {} new error(s), so it was kept; the first is {} in {}: {}",
                added.len(),
                first.rule,
                if first.file.is_empty() {
                    "the tree"
                } else {
                    first.file.as_str()
                },
                first.message
            ),
            report: Report::from_diagnostics(added),
        });
    }
    if read_current(root, &rel)? != current {
        return Err(WriteError::Precondition {
            message: format!("{rel} changed while the delete was being validated"),
            current: read_current(root, &rel)?.map(|b| (loader::etag(&b), String::from_utf8_lossy(&b).into_owned())),
        });
    }
    remove_at(root, &rel)?;
    Ok(Deleted {
        resource: resource.to_string(),
        file: rel,
        report: after,
    })
}

/// The resource's body, as JSON for the response.
pub fn written_json(w: &Written) -> Value {
    serde_json::json!({
        "resource": w.resource,
        "file": w.file,
        "etag": w.etag,
        "created": w.created,
        "report": {
            "valid": w.report.valid,
            "errors": w.report.errors,
            "warnings": w.report.warnings,
            "notes": w.report.notes,
            "diagnostics": w.report.diagnostics,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resources_map_to_files() {
        let f = |r: &str| target(r).map(|t| t.file().to_string());
        assert_eq!(f("factory").unwrap(), "factory.yaml");
        assert_eq!(target("blueprint").unwrap(), Target::Blueprint);
        assert_eq!(f("workers/implementer").unwrap(), "workers/implementer/worker.md");
        assert_eq!(
            f("workers/auditor/skills/review-diff").unwrap(),
            "workers/auditor/skills/review-diff/SKILL.md"
        );
        assert_eq!(f("skills/lang/rust").unwrap(), "skills/lang/rust/SKILL.md");
        assert_eq!(f("runners/linux").unwrap(), "runners/linux.yaml");
        assert_eq!(f("benchmarks/s/tasks/t").unwrap(), "benchmarks/s/tasks/t.yaml");
        assert_eq!(f("prompts/stages/spec.md").unwrap(), "stages/spec.md");
        for bad in [
            "",
            "workers",
            "workers/../x",
            "workers/.hidden",
            "../factory",
            "/etc/passwd",
            "workers/a/b",
            "prompts/stages/x.txt",
            "prompts/workers/a/worker.md",
            "prompts/factory.yaml",
            "workers/a%2Fb",
            "unknown/x",
        ] {
            assert!(target(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn blueprint_splice_keeps_the_rest_of_the_file() {
        let factory = "schemaVersion: \"0.1\"\n# names it\nname: x\nblueprint:\n  worker: a\n  stages:\n    s: {worker: a}\n\n# trailing\nx-forge: {}\n";
        let out = splice_blueprint(factory, "worker: b\nstages:\n  t:\n    worker: b\n").unwrap();
        assert_eq!(
            out,
            "schemaVersion: \"0.1\"\n# names it\nname: x\nblueprint:\n  worker: b\n  stages:\n    t:\n      worker: b\n\n# trailing\nx-forge: {}\n"
        );
        let out = splice_blueprint("name: x", "worker: b\n").unwrap();
        assert_eq!(out, "name: x\nblueprint:\n  worker: b\n");
        assert!(splice_blueprint("name: x\n", "- a\n").is_err());
        assert!(splice_blueprint("name: x\n", "worker: [\n").is_err());
    }

    #[test]
    fn preconditions() {
        let tag = loader::etag(b"x");
        let p = |m: Option<&str>, n: Option<&str>| Preconditions {
            if_match: m.map(String::from),
            if_none_match: n.map(String::from),
        };
        assert!(check_preconditions("f", &p(Some(&tag), None), Some(b"x")).is_ok());
        assert!(check_preconditions("f", &p(Some("*"), None), Some(b"x")).is_ok());
        assert!(matches!(
            check_preconditions("f", &p(Some("\"old\""), None), Some(b"x")),
            Err(WriteError::Precondition { current: Some(_), .. })
        ));
        assert!(matches!(
            check_preconditions("f", &p(Some(&tag), None), None),
            Err(WriteError::Precondition { .. })
        ));
        assert!(check_preconditions("f", &p(None, Some("*")), None).is_ok());
        assert!(matches!(
            check_preconditions("f", &p(None, Some("*")), Some(b"x")),
            Err(WriteError::Precondition { .. })
        ));
        assert!(matches!(
            check_preconditions("f", &p(None, None), Some(b"x")),
            Err(WriteError::PreconditionRequired(_))
        ));
    }
}
