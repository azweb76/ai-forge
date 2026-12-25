//! Runs every case in `tests/fixtures/cases` through `POST /validate`.
//!
//! A case copies a valid base tree, patches it, and lists the diagnostics it expects. Each
//! expected `{severity, rule}` must be reported, and no other error or warning may be, except
//! those listed under `also`.

mod common;

use axum::body::Body;
use common::*;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;

fn apply(root: &Path, patch: &Value, case: &str) {
    let file = patch["file"]
        .as_str()
        .unwrap_or_else(|| panic!("{case}: patch without file"));
    let path = root.join(file);
    if patch["delete"] == true {
        if path.is_dir() {
            std::fs::remove_dir_all(&path).unwrap();
        } else {
            std::fs::remove_file(&path).unwrap_or_else(|e| panic!("{case}: delete {file}: {e}"));
        }
    } else if let Some(text) = patch["write"].as_str() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
    } else {
        let from = patch["replace"]
            .as_str()
            .unwrap_or_else(|| panic!("{case}: patch needs write, replace or delete"));
        let to = patch["with"]
            .as_str()
            .unwrap_or_else(|| panic!("{case}: replace without with"));
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{case}: read {file}: {e}"));
        assert!(text.contains(from), "{case}: {file} does not contain {from:?}");
        let text = if patch["all"] == true {
            text.replace(from, to)
        } else {
            text.replacen(from, to, 1)
        };
        std::fs::write(&path, text).unwrap();
    }
}

fn pairs(v: &Value) -> BTreeSet<(String, String)> {
    v.as_array()
        .into_iter()
        .flatten()
        .map(|d| {
            (
                d["severity"].as_str().unwrap().to_string(),
                d["rule"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

#[tokio::test]
async fn every_case_reports_what_it_expects() {
    let dir = fixtures().join("cases");
    let mut names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "yaml"))
        .collect();
    names.sort();
    assert!(names.len() > 50, "expected the fixture cases");

    let mut failures = Vec::new();
    let mut covered = BTreeSet::new();
    for path in &names {
        let case = path.file_name().unwrap().to_string_lossy().to_string();
        let text = std::fs::read_to_string(path).unwrap();
        let spec = forge_core::yaml::parse_document(&text)
            .unwrap_or_else(|e| panic!("{case}: {e:?}"))
            .value;
        let base = spec["base"].as_str().unwrap_or_else(|| panic!("{case}: no base"));
        let tree = tempfile::tempdir().unwrap();
        copy_tree(&fixtures().join("valid").join(base), tree.path());
        for patch in spec["patch"].as_array().into_iter().flatten() {
            apply(tree.path(), patch, &case);
        }

        let app = app(tree.path());
        let (resp, report) = send_json(
            &app,
            authed("POST", "/factories/default/validate")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(resp.status(), 200, "{case}");

        let expected = pairs(&spec["expect"]);
        assert!(!expected.is_empty(), "{case}: expects nothing");
        let allowed: BTreeSet<_> = expected.union(&pairs(&spec["also"])).cloned().collect();
        let got = pairs(&report["diagnostics"]);
        let missing: Vec<_> = expected.difference(&got).collect();
        let extra: Vec<_> = got
            .iter()
            .filter(|(sev, _)| sev != "note")
            .filter(|p| !allowed.contains(*p))
            .collect();
        if !missing.is_empty() || !extra.is_empty() {
            failures.push(format!("{case}: missing {missing:?}, unexpected {extra:?}"));
        }
        let wants_error = expected.iter().any(|(s, _)| s == "error");
        if report["valid"] != Value::Bool(!wants_error) {
            failures.push(format!("{case}: valid is {}", report["valid"]));
        }
        covered.extend(expected.into_iter().map(|(_, r)| r));
    }
    assert!(
        failures.is_empty(),
        "{} case(s) failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
    eprintln!("{} cases, {} rules covered", names.len(), covered.len());
}

#[test]
fn factory_maintainer_example_validates_and_scopes_its_skills() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/factory-maintainer");
    let checked = forge_core::validate::check(&root);
    assert!(checked.report.valid, "{:#?}", checked.report.diagnostics);
    let snapshot = forge_core::snapshot::Snapshot::take(&checked).unwrap();
    assert_eq!(
        snapshot
            .skills_for("maintainer")
            .iter()
            .map(|skill| skill.name.as_str())
            .collect::<Vec<_>>(),
        ["inspect-forge", "edit-factory"]
    );
    assert_eq!(
        snapshot
            .skills_for("reviewer")
            .iter()
            .map(|skill| skill.name.as_str())
            .collect::<Vec<_>>(),
        ["inspect-forge", "review-factory"]
    );
    let gate = checked
        .tree
        .factory_value()
        .unwrap()
        .pointer("/blueprint/stages/plan/gates/approve-plan")
        .unwrap();
    assert!(gate.get("when").is_none());
}
