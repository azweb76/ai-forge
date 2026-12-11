//! Loader rules that need bytes or file types a YAML case cannot express.

mod common;

use common::*;
use forge_core::diagnostics::Severity;
use forge_core::validate;

fn full() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    copy_tree(&fixtures().join("valid/full"), dir.path());
    dir
}

fn rules(dir: &std::path::Path) -> Vec<(Severity, String, String)> {
    forge_core::schemas::init();
    validate::check(dir)
        .report
        .diagnostics
        .into_iter()
        .filter(|d| d.severity != Severity::Note)
        .map(|d| (d.severity, d.rule, d.file))
        .collect()
}

#[test]
fn the_full_fixture_is_clean() {
    let dir = full();
    assert_eq!(rules(dir.path()), vec![]);
}

#[test]
fn non_utf8_files_are_errors() {
    let dir = full();
    std::fs::write(
        dir.path().join("workers/auditor/worker.md"),
        b"---\nname: a\xff\n---\nHi\n",
    )
    .unwrap();
    let got = rules(dir.path());
    assert!(
        got.contains(&(
            Severity::Error,
            "file-encoding".into(),
            "workers/auditor/worker.md".into()
        )),
        "{got:?}"
    );
}

#[test]
fn oversized_files_are_errors() {
    let dir = full();
    let big = format!(
        "---\nrunner: linux\n---\n{}\n",
        "x".repeat(forge_core::loader::MAX_FILE_BYTES as usize)
    );
    std::fs::write(dir.path().join("workers/auditor/worker.md"), big).unwrap();
    let got = rules(dir.path());
    assert!(
        got.contains(&(
            Severity::Error,
            "file-too-large".into(),
            "workers/auditor/worker.md".into()
        )),
        "{got:?}"
    );
}

#[test]
fn crlf_line_endings_are_read_as_lf() {
    let dir = full();
    let path = dir.path().join("workers/auditor/worker.md");
    let text = std::fs::read_to_string(&path).unwrap().replace('\n', "\r\n");
    std::fs::write(&path, text).unwrap();
    assert_eq!(rules(dir.path()), vec![]);
}

#[cfg(unix)]
#[test]
fn symlinks_are_not_followed() {
    let dir = full();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("secret.md"), "outside the tree\n").unwrap();

    // A symlinked worker directory is ignored, with a warning.
    std::os::unix::fs::symlink(dir.path().join("workers/auditor"), dir.path().join("workers/linked")).unwrap();
    // A symlinked prompt file is not read.
    let prompt = dir.path().join("stages/spec.md");
    std::fs::remove_file(&prompt).unwrap();
    std::os::unix::fs::symlink(outside.path().join("secret.md"), &prompt).unwrap();

    let got = rules(dir.path());
    assert!(
        got.contains(&(Severity::Warning, "symlink-ignored".into(), "workers/linked".into())),
        "{got:?}"
    );
    assert!(
        got.contains(&(Severity::Error, "prompt-file".into(), "factory.yaml".into())),
        "{got:?}"
    );
    let checked = validate::check(dir.path());
    assert!(checked.tree.workers.iter().all(|w| w.id != "linked"));
}

#[cfg(unix)]
#[test]
fn a_symlinked_factory_yaml_is_not_read() {
    let dir = full();
    let outside = tempfile::tempdir().unwrap();
    std::fs::rename(dir.path().join("factory.yaml"), outside.path().join("factory.yaml")).unwrap();
    std::os::unix::fs::symlink(outside.path().join("factory.yaml"), dir.path().join("factory.yaml")).unwrap();
    let got = rules(dir.path());
    assert!(
        got.iter().any(|(s, r, _)| *s == Severity::Error && r == "factory-file"),
        "{got:?}"
    );
}
