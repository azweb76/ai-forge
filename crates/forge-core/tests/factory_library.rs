use std::path::Path;

use forge_core::{intake, resolve, validate};
use serde_json::json;

fn factory() -> validate::Checked {
    forge_core::schemas::init();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../factory-library/intent-to-change");
    let checked = validate::check(&path);
    assert!(checked.report.valid, "{:#?}", checked.report.diagnostics);
    checked
}

#[test]
fn intent_to_change_allows_only_one_repair() {
    let checked = factory();
    let blueprint = checked.blueprint.unwrap();
    assert_eq!(blueprint.worker, "verifier");
    assert_eq!(blueprint.scopes.len(), 1);
    assert_eq!(blueprint.scopes[0].start.len(), 1);
    assert_eq!(blueprint.scopes[0].start[0].target, "spec");

    let stages: Vec<_> = blueprint
        .stages
        .iter()
        .map(|stage| {
            let targets: Vec<_> = stage.to.iter().map(|edge| edge.target.as_str()).collect();
            (stage.name.as_str(), stage.worker.as_str(), targets)
        })
        .collect();
    assert_eq!(
        stages,
        [
            ("spec", "spec-author", vec!["implement"]),
            ("implement", "implementer", vec!["verify"]),
            ("verify", "verifier", vec!["repair", "end"]),
            ("repair", "implementer", vec!["verify-repair"]),
            ("verify-repair", "verifier", vec!["end"]),
        ]
    );

    let factory = checked.tree.factory_value().unwrap();
    for (id, model, effort) in [
        ("spec-author", "haiku", "low"),
        ("implementer", "sonnet", "medium"),
        ("verifier", "sonnet", "low"),
    ] {
        let worker = checked.tree.workers.iter().find(|worker| worker.id == id).unwrap();
        let resolved = resolve::resolve(factory, id, &worker.data.as_ref().unwrap().front.value).unwrap();
        assert_eq!(resolved.executor(), "claude-code");
        assert_eq!(resolved.model(), model);
        assert_eq!(resolved.reasoning_level(), effort);
        assert!(resolved.runner.is_none());
        assert!(resolved.secrets.is_empty());
    }
}

#[test]
fn github_open_event_carries_issue_context_into_the_factory() {
    let checked = factory();
    let mut automation = checked.tree.automations[0].data.as_ref().unwrap().front.value.clone();
    assert_eq!(automation["enabled"], false);
    automation["enabled"] = json!(true);
    automation["triggers"][0]["filter"] = json!({ "repos": ["example/target"] });
    let payload = json!({
        "action": "opened",
        "issue": {
            "number": 1,
            "title": "Hello World Script",
            "body": "Create a python script that prints hello world",
            "html_url": "https://github.com/example/target/issues/1"
        },
        "repository": { "full_name": "example/target" }
    });
    let (name, supported) = intake::github_event("issues", &payload);
    assert!(supported);
    let event = intake::Event {
        provider: "github",
        event: &name,
        webhook: None,
        payload: &payload,
    };
    let verdicts = intake::verdicts(&event, &[("issue-opened".into(), automation)]);
    assert_eq!(verdicts.len(), 1);
    assert!(verdicts[0].matched);
    let materials = intake::materials(&event, Some("fixture"), &verdicts[0]);
    assert_eq!(materials["event"], "issue_created");
    assert_eq!(materials["title"], payload["issue"]["title"]);
    assert_eq!(materials["body"], payload["issue"]["body"]);
    assert_eq!(materials["url"], payload["issue"]["html_url"]);
}

#[test]
fn emulated_issue_can_be_scoped_to_one_webhook_and_issue() {
    let payload = json!({
        "action": "opened",
        "issue": {
            "number": 1,
            "title": "Hello World Script",
            "body": "Create a python script that prints hello world",
            "html_url": "https://github.com/example/target/issues/1"
        },
        "repository": { "full_name": "example/target" }
    });
    let automations = [(
        "emulate-issue".into(),
        json!({
            "triggers": [{
                "provider": "webhook",
                "event": "received",
                "filter": {
                    "webhook": "existing-hook",
                    "payload": {
                        "action": "opened",
                        "repository.full_name": "example/target",
                        "issue.number": 1
                    }
                }
            }]
        }),
    )];
    let event = intake::Event {
        provider: "webhook",
        event: "received",
        webhook: Some("existing-hook"),
        payload: &payload,
    };
    let verdicts = intake::verdicts(&event, &automations);
    assert_eq!(verdicts.len(), 1);
    assert!(verdicts[0].matched);
    let materials = intake::materials(&event, Some("fixture"), &verdicts[0]);
    let delivery: serde_json::Value = serde_json::from_str(materials["body"].as_str().unwrap()).unwrap();
    assert_eq!(delivery["issue"], payload["issue"]);
    assert_eq!(materials["url"], payload["issue"]["html_url"]);

    let mut other_issue = payload.clone();
    other_issue["issue"]["number"] = json!(2);
    let other_event = intake::Event {
        payload: &other_issue,
        ..event
    };
    assert!(!intake::verdicts(&other_event, &automations)[0].matched);
}
