//! Reads a factory tree from disk (Open Factory Spec §2 and §3).
//!
//! Only the spec's own paths are read. Symlinks are never followed. Files are read as UTF-8 with
//! line endings normalised to LF. Markdown resources are split into YAML frontmatter and a raw
//! body. Every problem found here becomes a diagnostic; nothing is fatal.

use crate::diagnostics::{Severity, Sink};
use crate::yaml::{self, Document, Pos};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

/// Largest file the loader reads.
pub const MAX_FILE_BYTES: u64 = 1024 * 1024;
/// Most directory entries the loader visits.
pub const MAX_ENTRIES: usize = 20_000;

/// A file-backed resource. `data` is `None` when the file could not be parsed.
#[derive(Debug, Clone)]
pub struct Loaded<T> {
    /// Path-derived identity (worker, automation, runner, webhook) or slug (scorer, suite, task).
    pub id: String,
    /// Path relative to the factory root, with `/` separators.
    pub file: String,
    pub etag: String,
    pub data: Option<T>,
}

#[derive(Debug, Clone)]
pub struct Markdown {
    pub front: Document,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkillScope {
    Factory,
    Worker(String),
}

#[derive(Debug, Clone)]
pub struct Skill {
    /// The skill directory relative to its `skills/` folder, such as `review` or `lang/rust`.
    pub name: String,
    pub scope: SkillScope,
    /// The `SKILL.md` path relative to the factory root.
    pub file: String,
    pub etag: String,
    /// Frontmatter, when the file has a readable one.
    pub front: Option<Value>,
}

#[derive(Debug, Clone)]
pub struct Suite {
    pub suite: Loaded<Document>,
    /// Task files in `tasks/`, keyed by slug, in name order.
    pub tasks: Vec<Loaded<Document>>,
}

#[derive(Debug, Clone, Default)]
pub struct Tree {
    pub root: PathBuf,
    pub factory: Option<Loaded<Document>>,
    pub workers: Vec<Loaded<Markdown>>,
    pub automations: Vec<Loaded<Markdown>>,
    pub runners: Vec<Loaded<Document>>,
    pub webhooks: Vec<Loaded<Document>>,
    pub scorers: Vec<Loaded<Markdown>>,
    pub suites: Vec<Suite>,
    pub skills: Vec<Skill>,
}

impl Tree {
    pub fn worker(&self, name: &str) -> Option<&Loaded<Markdown>> {
        self.workers.iter().find(|w| w.id == name)
    }

    pub fn has_runner(&self, name: &str) -> bool {
        self.runners.iter().any(|r| r.id == name)
    }

    /// The factory mapping, when `factory.yaml` parsed.
    pub fn factory_value(&self) -> Option<&Value> {
        self.factory.as_ref()?.data.as_ref().map(|d| &d.value)
    }
}

pub fn etag(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let hex: String = digest.iter().take(16).map(|b| format!("{b:02x}")).collect();
    format!("\"{hex}\"")
}

/// Reads the tree rooted at `root`.
pub fn load(root: &Path, sink: &mut Sink) -> Tree {
    let mut l = Loader {
        root: root.to_path_buf(),
        sink,
        entries: 0,
    };
    let mut tree = Tree {
        root: root.to_path_buf(),
        ..Default::default()
    };

    match fs::symlink_metadata(root) {
        Ok(m) if m.is_dir() => {}
        _ => {
            l.sink.push(
                Severity::Error,
                "factory-file",
                "",
                "",
                None,
                format!("the factory root {} is not a directory", root.display()),
            );
            return tree;
        }
    }

    let root_entries = l.list("");
    let has = |name: &str, want_dir: bool| {
        root_entries.iter().any(|e| {
            e.name == name
                && (if want_dir {
                    e.kind == EntryKind::Dir
                } else {
                    e.kind == EntryKind::File
                })
        })
    };

    if has("factory.yaml", false) {
        tree.factory = l.load_yaml_file("factory", "factory.yaml");
    } else {
        l.sink.push(
            Severity::Error,
            "factory-file",
            "factory.yaml",
            "",
            None,
            "the tree has no factory.yaml at its root",
        );
    }
    if has("factory.yml", false) {
        l.warn_unrecognized("factory.yml", "the factory file is factory.yaml");
    }

    if has("workers", true) {
        for dir in l.dirs_in("workers") {
            let rel = format!("workers/{}", dir);
            let entries = l.list(&rel);
            if entries
                .iter()
                .any(|e| e.name == "worker.md" && e.kind == EntryKind::File)
            {
                if let Some(w) = l.load_markdown_file(&dir, &format!("{rel}/worker.md")) {
                    tree.workers.push(w);
                }
            } else {
                l.missing(&rel, "worker.md");
            }
            if entries.iter().any(|e| e.name == "skills" && e.kind == EntryKind::Dir) {
                l.load_skills(
                    &format!("{rel}/skills"),
                    SkillScope::Worker(dir.clone()),
                    &mut tree.skills,
                );
            }
        }
        l.check_identities("workers", tree.workers.iter().map(|w| w.id.as_str()));
    }

    if has("skills", true) {
        l.load_skills("skills", SkillScope::Factory, &mut tree.skills);
    }

    if has("automations", true) {
        for dir in l.dirs_in("automations") {
            let rel = format!("automations/{dir}");
            if l.list(&rel)
                .iter()
                .any(|e| e.name == "automation.md" && e.kind == EntryKind::File)
            {
                if let Some(a) = l.load_markdown_file(&dir, &format!("{rel}/automation.md")) {
                    tree.automations.push(a);
                }
            } else {
                l.missing(&rel, "automation.md");
            }
        }
        l.check_identities("automations", tree.automations.iter().map(|a| a.id.as_str()));
    }

    for (folder, out) in [("runners", &mut tree.runners), ("webhooks", &mut tree.webhooks)] {
        if !has(folder, true) {
            continue;
        }
        for e in l.list(folder) {
            let rel = format!("{folder}/{}", e.name);
            match (e.kind, e.name.strip_suffix(".yaml")) {
                (EntryKind::File, Some(stem)) => {
                    if let Some(r) = l.load_yaml_file(stem, &rel) {
                        out.push(r);
                    }
                }
                (EntryKind::Symlink, _) => {}
                _ => l.warn_unrecognized(&rel, &format!("{folder} are {folder}/<name>.yaml files")),
            }
        }
        l.check_identities(folder, out.iter().map(|r| r.id.as_str()));
    }

    if has("scorers", true) {
        for dir in l.dirs_in("scorers") {
            let rel = format!("scorers/{dir}");
            if l.list(&rel)
                .iter()
                .any(|e| e.name == "scorer.md" && e.kind == EntryKind::File)
            {
                if let Some(s) = l.load_markdown_file(&dir, &format!("{rel}/scorer.md")) {
                    tree.scorers.push(s);
                }
            } else {
                l.missing(&rel, "scorer.md");
            }
        }
    }

    if has("benchmarks", true) {
        for dir in l.dirs_in("benchmarks") {
            let rel = format!("benchmarks/{dir}");
            let entries = l.list(&rel);
            if !entries
                .iter()
                .any(|e| e.name == "suite.yaml" && e.kind == EntryKind::File)
            {
                l.missing(&rel, "suite.yaml");
                continue;
            }
            let Some(suite) = l.load_yaml_file(&dir, &format!("{rel}/suite.yaml")) else {
                continue;
            };
            let mut tasks = Vec::new();
            if entries.iter().any(|e| e.name == "tasks" && e.kind == EntryKind::Dir) {
                let trel = format!("{rel}/tasks");
                for e in l.list(&trel) {
                    let frel = format!("{trel}/{}", e.name);
                    match (e.kind, e.name.strip_suffix(".yaml")) {
                        (EntryKind::File, Some(stem)) => {
                            if let Some(t) = l.load_yaml_file(stem, &frel) {
                                tasks.push(t);
                            }
                        }
                        (EntryKind::Symlink, _) => {}
                        _ => l.warn_unrecognized(&frel, "benchmark tasks are tasks/<task-slug>.yaml files"),
                    }
                }
            }
            tree.suites.push(Suite { suite, tasks });
        }
    }

    tree
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EntryKind {
    File,
    Dir,
    Symlink,
    Other,
}

struct Entry {
    name: String,
    kind: EntryKind,
}

struct Loader<'a> {
    root: PathBuf,
    sink: &'a mut Sink,
    entries: usize,
}

impl Loader<'_> {
    /// Lists a directory, sorted by name, skipping dot-files. Symlinks are reported and returned
    /// with kind `Symlink` so callers never follow them.
    fn list(&mut self, rel: &str) -> Vec<Entry> {
        let dir = self.root.join(rel);
        let Ok(rd) = fs::read_dir(&dir) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for item in rd.flatten() {
            let Some(name) = item.file_name().to_str().map(str::to_string) else {
                self.sink.push(
                    Severity::Error,
                    "path-identity",
                    rel,
                    "",
                    None,
                    "a file name in this directory is not valid UTF-8",
                );
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            self.entries += 1;
            if self.entries > MAX_ENTRIES {
                if self.entries == MAX_ENTRIES + 1 {
                    self.sink.push(
                        Severity::Error,
                        "tree-too-large",
                        "",
                        "",
                        None,
                        format!("the tree has more than {MAX_ENTRIES} entries in spec directories"),
                    );
                }
                break;
            }
            let kind = match fs::symlink_metadata(item.path()) {
                Ok(m) if m.file_type().is_symlink() => EntryKind::Symlink,
                Ok(m) if m.is_dir() => EntryKind::Dir,
                Ok(m) if m.is_file() => EntryKind::File,
                _ => EntryKind::Other,
            };
            let path = join_rel(rel, &name);
            if kind == EntryKind::Symlink {
                self.sink.push(
                    Severity::Warning,
                    "symlink-ignored",
                    &path,
                    "",
                    None,
                    "symlinks are not followed; this entry is ignored",
                );
            }
            out.push(Entry { name, kind });
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    fn dirs_in(&mut self, rel: &str) -> Vec<String> {
        let mut dirs = Vec::new();
        for e in self.list(rel) {
            match e.kind {
                EntryKind::Dir => dirs.push(e.name),
                EntryKind::Symlink => {}
                _ => self.warn_unrecognized(
                    &join_rel(rel, &e.name),
                    &format!("{rel} holds one directory per resource"),
                ),
            }
        }
        dirs
    }

    fn missing(&mut self, dir: &str, file: &str) {
        self.sink.push(
            Severity::Error,
            "resource-file-missing",
            dir,
            "",
            None,
            format!("{dir} has no {file}; the directory does not define a resource"),
        );
    }

    fn warn_unrecognized(&mut self, rel: &str, why: &str) {
        self.sink.push(
            Severity::Warning,
            "unrecognized-file",
            rel,
            "",
            None,
            format!("not read: {why}"),
        );
    }

    /// Path-derived names must be usable as identities: no whitespace or control characters, and
    /// no two names that differ only by case (they collide on case-insensitive file systems).
    fn check_identities<'n>(&mut self, folder: &str, names: impl Iterator<Item = &'n str>) {
        let mut seen: BTreeMap<String, String> = BTreeMap::new();
        for name in names {
            if name.trim().len() != name.len() || name.is_empty() || name.chars().any(|c| c.is_control()) {
                self.sink.push(
                    Severity::Error,
                    "path-identity",
                    &format!("{folder}/{name}"),
                    "",
                    None,
                    format!("`{name}` is not a usable identity: it is empty, has leading or trailing whitespace, or holds a control character"),
                );
            }
            if let Some(other) = seen.insert(name.to_lowercase(), name.to_string()) {
                self.sink.push(
                    Severity::Error,
                    "path-identity",
                    &format!("{folder}/{name}"),
                    "",
                    None,
                    format!("`{name}` and `{other}` differ only by case"),
                );
            }
        }
    }

    /// Reads a file: no symlinks, at most `MAX_FILE_BYTES`, UTF-8, LF line endings.
    fn read_text(&mut self, rel: &str) -> Option<(String, String)> {
        let path = self.root.join(rel);
        let meta = fs::symlink_metadata(&path).ok()?;
        // Callers only read entries listed as files, but refuse a symlink here too.
        if meta.file_type().is_symlink() || !meta.is_file() {
            return None;
        }
        if meta.len() > MAX_FILE_BYTES {
            self.sink.push(
                Severity::Error,
                "file-too-large",
                rel,
                "",
                None,
                format!("the file is larger than {MAX_FILE_BYTES} bytes"),
            );
            return None;
        }
        let bytes = fs::read(&path).ok()?;
        let etag = etag(&bytes);
        match String::from_utf8(bytes) {
            Ok(text) => Some((normalize(&text), etag)),
            Err(e) => {
                self.sink.push(
                    Severity::Error,
                    "file-encoding",
                    rel,
                    "",
                    None,
                    format!(
                        "the file is not UTF-8 (invalid byte at offset {})",
                        e.utf8_error().valid_up_to()
                    ),
                );
                None
            }
        }
    }

    fn load_yaml_file(&mut self, id: &str, rel: &str) -> Option<Loaded<Document>> {
        let (text, etag) = self.read_text(rel)?;
        let data = match yaml::parse_document(&text) {
            Ok(doc) if doc.value.is_object() => Some(doc),
            Ok(doc) => {
                self.sink.push(
                    Severity::Error,
                    "yaml-not-mapping",
                    rel,
                    "",
                    doc.pos(""),
                    "the file must hold a single YAML mapping",
                );
                None
            }
            Err(errors) => {
                self.yaml_errors(rel, errors, 0);
                None
            }
        };
        Some(Loaded {
            id: id.to_string(),
            file: rel.to_string(),
            etag,
            data,
        })
    }

    fn load_markdown_file(&mut self, id: &str, rel: &str) -> Option<Loaded<Markdown>> {
        let (text, etag) = self.read_text(rel)?;
        let data = match split_frontmatter(&text) {
            Err(msg) => {
                self.sink.push(
                    Severity::Error,
                    "frontmatter-fence",
                    rel,
                    "",
                    Some(Pos { line: 1, col: 1 }),
                    msg,
                );
                None
            }
            Ok((front, body)) => match yaml::parse(front) {
                Err(errors) => {
                    self.yaml_errors(rel, errors, 1);
                    None
                }
                Ok(node) => {
                    let mut doc = yaml::to_document(&node);
                    shift_lines(&mut doc, 1);
                    if doc.value.is_null() {
                        doc.value = Value::Object(Default::default());
                    }
                    if doc.value.is_object() {
                        Some(Markdown {
                            front: doc,
                            body: body.to_string(),
                        })
                    } else {
                        self.sink.push(
                            Severity::Error,
                            "yaml-not-mapping",
                            rel,
                            "",
                            doc.pos(""),
                            "the frontmatter must be a YAML mapping",
                        );
                        None
                    }
                }
            },
        };
        Some(Loaded {
            id: id.to_string(),
            file: rel.to_string(),
            etag,
            data,
        })
    }

    fn yaml_errors(&mut self, rel: &str, errors: Vec<yaml::YamlError>, line_offset: usize) {
        for e in errors {
            let pos = Pos {
                line: e.pos.line + line_offset,
                col: e.pos.col,
            };
            self.sink
                .push(Severity::Error, e.rule, rel, &e.pointer, Some(pos), e.message);
        }
    }

    /// Finds every `SKILL.md` below `rel`. The skill's name is its directory below `rel`.
    fn load_skills(&mut self, rel: &str, scope: SkillScope, out: &mut Vec<Skill>) {
        let mut stack = vec![String::new()];
        while let Some(sub) = stack.pop() {
            let dir = join_rel(rel, &sub);
            let entries = self.list(&dir);
            for e in &entries {
                match e.kind {
                    EntryKind::Dir => stack.push(join_rel(&sub, &e.name)),
                    EntryKind::File if e.name == "SKILL.md" => {
                        let file = format!("{dir}/SKILL.md");
                        let Some((text, etag)) = self.read_text(&file) else {
                            continue;
                        };
                        let front = split_frontmatter(&text)
                            .ok()
                            .and_then(|(f, _)| yaml::parse_document(f).ok())
                            .map(|d| d.value);
                        out.push(Skill {
                            name: if sub.is_empty() { "".into() } else { sub.clone() },
                            scope: scope.clone(),
                            file,
                            etag,
                            front,
                        });
                    }
                    _ => {}
                }
            }
        }
        out.sort_by(|a, b| a.file.cmp(&b.file));
    }
}

fn join_rel(a: &str, b: &str) -> String {
    match (a.is_empty(), b.is_empty()) {
        (true, _) => b.to_string(),
        (_, true) => a.to_string(),
        _ => format!("{a}/{b}"),
    }
}

/// Strips a byte-order mark and normalises CRLF and CR to LF.
pub fn normalize(text: &str) -> String {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Splits `---` frontmatter from the body. The file must open with a fence line and contain a
/// closing fence line.
pub fn split_frontmatter(text: &str) -> Result<(&str, &str), String> {
    let is_fence = |line: &str| line.trim_end_matches([' ', '\t']) == "---";
    let first_end = text.find('\n').unwrap_or(text.len());
    if !is_fence(&text[..first_end]) {
        return Err("the file must begin with a `---` frontmatter fence".into());
    }
    let mut start = (first_end + 1).min(text.len());
    let front_start = start;
    while start < text.len() {
        let end = text[start..].find('\n').map(|i| start + i).unwrap_or(text.len());
        if is_fence(&text[start..end]) {
            let body_start = (end + 1).min(text.len());
            return Ok((&text[front_start..start], &text[body_start..]));
        }
        start = end + 1;
    }
    Err("the frontmatter has no closing `---` fence".into())
}

fn shift_lines(doc: &mut Document, by: usize) {
    for p in doc.positions.values_mut().chain(doc.key_positions.values_mut()) {
        p.line += by;
    }
}

/// Resolves a path relative to the factory root without leaving it and without following
/// symlinks. Returns the normalised relative path when it names a regular file.
pub fn resolve_inside(root: &Path, rel: &str) -> Result<String, String> {
    let p = Path::new(rel);
    if p.is_absolute() || rel.starts_with('/') || rel.starts_with('\\') {
        return Err("the path must be relative to the factory root".into());
    }
    let mut parts: Vec<String> = Vec::new();
    for c in p.components() {
        match c {
            Component::Normal(s) => parts.push(s.to_str().ok_or("the path is not UTF-8")?.to_string()),
            Component::CurDir => {}
            Component::ParentDir => {
                if parts.pop().is_none() {
                    return Err("the path leaves the factory root".into());
                }
            }
            _ => return Err("the path must be relative to the factory root".into()),
        }
    }
    if parts.is_empty() {
        return Err("the path is empty".into());
    }
    let mut at = root.to_path_buf();
    for (i, part) in parts.iter().enumerate() {
        at.push(part);
        let meta = fs::symlink_metadata(&at).map_err(|_| "the file does not exist".to_string())?;
        if meta.file_type().is_symlink() {
            return Err("the path goes through a symlink, which is not followed".into());
        }
        let last = i + 1 == parts.len();
        if last && !meta.is_file() {
            return Err("the path is not a regular file".into());
        }
    }
    Ok(parts.join("/"))
}

/// Reads a UTF-8 file inside the root, refusing symlinks, with line endings normalised to LF.
pub fn read_inside(root: &Path, rel: &str) -> Result<String, String> {
    let rel = resolve_inside(root, rel)?;
    let path = root.join(&rel);
    let meta = fs::symlink_metadata(&path).map_err(|e| format!("{rel}: {e}"))?;
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!("{rel} is larger than {MAX_FILE_BYTES} bytes"));
    }
    let bytes = fs::read(&path).map_err(|e| format!("{rel}: {e}"))?;
    let text = String::from_utf8(bytes).map_err(|_| format!("{rel} is not UTF-8"))?;
    Ok(normalize(&text))
}

/// Reads a file inside the root for its entity tag.
pub fn file_etag(root: &Path, rel: &str) -> Option<String> {
    fs::read(root.join(rel)).ok().map(|b| etag(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frontmatter_split() {
        assert_eq!(
            split_frontmatter("---\na: 1\n---\nbody\n").unwrap(),
            ("a: 1\n", "body\n")
        );
        assert_eq!(split_frontmatter("---\n---\n").unwrap(), ("", ""));
        assert_eq!(split_frontmatter("--- \na: 1\n---").unwrap(), ("a: 1\n", ""));
        assert!(split_frontmatter("a: 1\n---\n").is_err());
        assert!(split_frontmatter("---\na: 1\n").is_err());
        assert!(split_frontmatter("").is_err());
    }

    #[test]
    fn normalizes_line_endings() {
        assert_eq!(normalize("\u{feff}a\r\nb\rc\n"), "a\nb\nc\n");
    }

    #[test]
    fn resolve_inside_stays_in_root() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("stages")).unwrap();
        fs::write(dir.path().join("stages/a.md"), "x").unwrap();
        assert_eq!(resolve_inside(dir.path(), "stages/a.md").unwrap(), "stages/a.md");
        assert_eq!(
            resolve_inside(dir.path(), "./stages/../stages/a.md").unwrap(),
            "stages/a.md"
        );
        assert!(resolve_inside(dir.path(), "../a.md").is_err());
        assert!(resolve_inside(dir.path(), "/etc/passwd").is_err());
        assert!(resolve_inside(dir.path(), "stages").is_err());
        assert!(resolve_inside(dir.path(), "stages/missing.md").is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.path().join("stages/a.md"), dir.path().join("link.md")).unwrap();
            assert!(resolve_inside(dir.path(), "link.md").is_err());
        }
    }
}
