use super::*;
use crate::snapshot::Worker;
use serde_json::json;

fn snapshot(catalog: bool) -> Snapshot {
    Snapshot {
        factory: json!({ "x-forge": { "context": { "skillCatalog": catalog } } }),
        workers: BTreeMap::from([(
            "dev".into(),
            Worker {
                front: json!({}),
                body: "Work.".into(),
            },
        )]),
        prompts: BTreeMap::new(),
        skills: Vec::new(),
        runners: BTreeMap::new(),
        scorers: BTreeMap::new(),
    }
}

fn scan(
    harness: &str,
    directory: &str,
    entries: &[(&str, Option<&str>)],
    snapshot: &Snapshot,
    budget: u64,
    complete: bool,
) -> Vec<Check> {
    let paths = entries
        .iter()
        .map(|(p, c)| ((*p).into(), c.map_or(56, str::len) as u64))
        .collect();
    let files = entries
        .iter()
        .filter_map(|(p, c)| Some(((*p).into(), (*c)?.into())))
        .collect();
    assess(Input {
        harness,
        directory,
        paths: &paths,
        files: &files,
        snapshot,
        worker: "dev",
        budget,
        complete,
    })
}

fn get<'a>(report: &'a [Check], id: &str) -> &'a Check {
    report.iter().find(|check| check.id == id).unwrap()
}

#[test]
fn codex_applies_overrides_and_selected_directory() {
    let report = scan(
        "codex",
        "app",
        &[
            ("AGENTS.md", Some("[shadowed](missing.md)")),
            ("AGENTS.override.md", Some("Root override")),
            ("app/AGENTS.md", Some("Selected")),
            ("app/AGENTS.override.md", Some("  ")),
            ("app/deep/AGENTS.md", Some("Later")),
            ("sibling/AGENTS.md", Some("Outside")),
            (
                "app/.agents/skills/test/SKILL.md",
                Some("---\nname: test\ndescription: Use to test.\n---\nRun tests"),
            ),
        ],
        &snapshot(false),
        2_000,
        true,
    );
    let guidance = get(&report, "instruction-discovery");
    let mode = |path| {
        guidance
            .sources
            .iter()
            .find(|source| source.path == path)
            .map(|source| source.mode.as_str())
    };
    assert_eq!(mode("AGENTS.md"), Some(SHADOWED));
    assert_eq!(mode("AGENTS.override.md"), Some(STARTUP));
    assert_eq!(mode("app/AGENTS.md"), Some(STARTUP));
    assert_eq!(mode("app/deep/AGENTS.md"), Some(ON_DEMAND));
    assert_eq!(mode("sibling/AGENTS.md"), None);
    assert!(report.iter().all(|check| check.status == "pass"));
}

#[test]
fn claude_distinguishes_rules_and_nested_memory() {
    let report = scan(
        "claude-code",
        "app",
        &[
            ("CLAUDE.md", Some("Root")),
            ("app/.claude/CLAUDE.md", Some("Application")),
            ("app/deep/CLAUDE.local.md", Some("Later")),
            (".claude/rules/static.md", Some("Static")),
            (
                ".claude/rules/conditional.md",
                Some("---\npaths: [src/**]\n---\nConditional"),
            ),
            ("AGENTS.md", Some("Fallback")),
        ],
        &snapshot(false),
        2_000,
        true,
    );
    let guidance = get(&report, "instruction-discovery");
    for (path, mode) in [
        ("CLAUDE.md", STARTUP),
        ("app/.claude/CLAUDE.md", STARTUP),
        (".claude/rules/static.md", STARTUP),
        (".claude/rules/conditional.md", ON_DEMAND),
        ("app/deep/CLAUDE.local.md", ON_DEMAND),
        ("AGENTS.md", SHADOWED),
    ] {
        assert!(
            guidance
                .sources
                .iter()
                .any(|source| source.path == path && source.mode == mode)
        );
    }
}

#[test]
fn claude_agents_fallback_requires_runtime_confirmation() {
    let report = scan(
        "claude-code",
        "",
        &[("AGENTS.md", Some("Guide"))],
        &snapshot(false),
        2_000,
        true,
    );
    assert_eq!(get(&report, "instruction-discovery").status, "unverified");
    assert_eq!(get(&report, "startup-budget").status, "unverified");
}

#[test]
fn oversized_scopes_prioritize_startup_and_cannot_pass() {
    let names: Vec<_> = (0..MAX_DOCUMENTS + 5).map(|i| format!(".sub{i}/AGENTS.md")).collect();
    let mut entries: Vec<_> = names.iter().map(|path| (path.as_str(), Some("Nested"))).collect();
    entries.push(("AGENTS.md", Some("Start here")));
    let report = scan("codex", "", &entries, &snapshot(false), 2_000, true);
    let guidance = get(&report, "instruction-discovery");
    assert_eq!(guidance.status, "unverified");
    assert_eq!(guidance.sources.first().unwrap().path, "AGENTS.md");
    assert_eq!(guidance.sources.len(), MAX_DOCUMENTS + 1); // Includes the factory worker.
    assert_eq!(get(&report, "startup-budget").status, "unverified");
}

#[test]
fn bounds_reference_evidence() {
    let lines = "[unresolved](missing.md)\n".repeat(MAX_REFERENCES_PER_FILE + 1);
    let report = scan(
        "codex",
        "",
        &[("AGENTS.md", Some(&lines))],
        &snapshot(false),
        2_000,
        true,
    );
    let references = get(&report, "local-references");
    assert_eq!(references.status, "fail");
    assert_eq!(references.evidence.len(), MAX_EVIDENCE + 1);
}

#[test]
fn missing_references_are_fails_only_with_complete_tree() {
    let entries = [
        (
            "app/AGENTS.md",
            Some("[valid](../docs/read%20me.md#section)\n[missing](lost.md)\n```\n[example](skip.md)\n```"),
        ),
        ("docs/read me.md", None),
    ];
    let complete = scan("codex", "app", &entries, &snapshot(false), 2_000, true);
    let references = get(&complete, "local-references");
    assert_eq!(references.status, "fail");
    assert_eq!(references.evidence.len(), 1);
    let partial = scan("codex", "app", &entries, &snapshot(false), 2_000, false);
    assert_eq!(get(&partial, "local-references").status, "unverified");
    assert!(
        partial
            .iter()
            .filter(|check| check.required)
            .all(|check| check.status != "pass")
    );
}

#[test]
fn rejects_malformed_skills_and_reports_unread_inputs() {
    let entries = [
        ("AGENTS.md", Some("Guide")),
        (
            ".agents/skills/malformed/SKILL.md",
            Some("---\nname: [broken\n---\nBody"),
        ),
    ];
    let report = scan("codex", "", &entries, &snapshot(false), 2_000, true);
    assert_eq!(get(&report, "skill-metadata").status, "fail");
    let report = scan("codex", "", &[("AGENTS.md", None)], &snapshot(false), 2_000, true);
    assert_eq!(get(&report, "instruction-discovery").status, "unverified");
    let report = scan("unknown", "", &entries, &snapshot(false), 2_000, true);
    assert!(
        report
            .iter()
            .filter(|check| check.required)
            .all(|check| check.status == "unverified")
    );
}

#[test]
fn includes_only_effective_forge_skills_in_startup_budget() {
    let entries = [("AGENTS.md", Some("Guide"))];
    let skill = |worker: Option<&str>| Skill {
        name: "review".into(),
        scope: if worker.is_some() { "worker" } else { "factory" }.into(),
        worker: worker.map(str::to_string),
        description: Some("Review code.".into()),
        content: "body ".repeat(100),
        references: BTreeMap::new(),
    };
    let mut factory = snapshot(false);
    factory.skills = vec![skill(None), skill(Some("dev")), skill(Some("other"))];
    let full = scan("codex", "", &entries, &factory, 60, true);
    assert_eq!(get(&full, "startup-budget").status, "fail");
    factory.factory["x-forge"]["context"]["skillCatalog"] = json!(true);
    let catalog = scan("codex", "", &entries, &factory, 60, true);
    assert_eq!(get(&catalog, "startup-budget").status, "pass");
    let sources = &get(&catalog, "skill-metadata").sources;
    assert_eq!(sources.len(), 3);
    assert_eq!(sources.iter().filter(|source| source.mode == STARTUP).count(), 1);
    assert_eq!(sources.iter().filter(|source| source.mode == SHADOWED).count(), 1);
}

#[test]
fn file_size_alone_is_advisory() {
    let large = "a".repeat(33_000);
    let report = scan(
        "codex",
        "",
        &[("AGENTS.md", Some(&large))],
        &snapshot(false),
        10_000,
        true,
    );
    assert_eq!(get(&report, "file-size").status, "advisory");
    assert!(
        report
            .iter()
            .filter(|check| check.required)
            .all(|check| check.status == "pass")
    );
}
