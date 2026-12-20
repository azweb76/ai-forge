mod common;

use axum::{Router, body::Body};
use common::*;
use forge_core::server::Options;
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::sync::Arc;

async fn post_as(app: &Router, token: &str, uri: &str, body: Value) -> (u16, Value) {
    let req = request("POST", uri)
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let (response, body) = send_json(app, req).await;
    (response.status().as_u16(), body)
}

#[tokio::test]
async fn claims_carry_the_effective_catalog_and_use_only_a_single_checkout() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/spec-driven");
    copy_tree(&example, root);
    let factory = root.join("factory.yaml");
    let text = fs::read_to_string(&factory).unwrap().replace("  runner: linux\n", "");
    fs::write(
        &factory,
        text.replace(
            "x-forge:\n",
            "x-forge:\n  context:\n    skillCatalog: true\n    repositoryRoot: true\n    directory: packages/app\n",
        ),
    )
    .unwrap();
    let skill = root.join("workers/foreman/skills/conventional-commits");
    fs::create_dir_all(skill.join("references")).unwrap();
    fs::write(
        skill.join("SKILL.md"),
        "---\nname: conventional-commits\ndescription: Foreman commit guidance\n---\nPrivate to the foreman.",
    )
    .unwrap();
    fs::write(skill.join("references/format.md"), "Frozen format reference").unwrap();

    let state = state_with(
        root,
        Options {
            secrets: Arc::new(|_| Some("fake-secret".into())),
            ..Options::default()
        },
    );
    let argv = ["claude", "{packet}", "{result}", "{workspace}"].map(str::to_owned);
    state.db().put_executor("claude-code", &argv, "test").unwrap();
    let app = forge_core::server::app(state);
    let (status, reg) = post_as(
        &app,
        RUNNER_TOKEN,
        "/runners/register",
        json!({ "machine": "test-box", "names": ["host"], "provider": "host", "capabilities":{"os":"macos"} }),
    )
    .await;
    assert_eq!(status, 200, "{reg:#}");
    let (status, run) = post_as(
        &app,
        TOKEN,
        "/factories/default/runs",
        json!({ "intent": "Add a flag" }),
    )
    .await;
    assert_eq!(status, 201, "{run:#}");
    fs::write(skill.join("references/format.md"), "Edited after start").unwrap();
    let (status, claim) = post_as(
        &app,
        RUNNER_TOKEN,
        "/sessions/claim",
        json!({ "machineId": reg["machineId"] }),
    )
    .await;
    assert_eq!(claim["session"]["platform"]["os"], "macos", "{claim:#}");
    assert_eq!(status, 200, "{claim:#}");
    assert_matches_schema("ClaimResponse", &claim);
    let session = &claim["session"];
    let instructions = &session["packet"]["instructions"];
    assert_eq!(instructions["workingDirectory"], "repos/acme/widgets/packages/app");
    assert_eq!(instructions["skillCatalog"], true);
    assert_eq!(instructions["skills"].as_array().unwrap().len(), 1);
    let skill = &instructions["skills"][0];
    assert_eq!(skill["scope"], "worker");
    assert_eq!(skill["references"]["references/format.md"], "Frozen format reference");
    assert_eq!(
        session["argv"],
        json!([
            "claude",
            "../../../../../.forge/packet.json",
            "../../../../../.forge/result.json",
            "../../../../.."
        ])
    );
    let prompt = session["prompt"].as_str().unwrap();
    assert!(prompt.contains("Foreman commit guidance"));
    assert!(prompt.contains("../../../../../.forge/skills/0/SKILL.md"));
    assert!(prompt.contains("../../../../../.forge/result.json"));
    assert!(!prompt.contains("Private to the foreman."));
    assert!(!prompt.contains("Frozen format reference"));

    let (status, run) = post_as(
        &app,
        TOKEN,
        "/factories/default/runs",
        json!({ "intent": "Update code and docs", "repositories": [{"owner": "acme", "name": "widgets-docs"}] }),
    )
    .await;
    assert_eq!(status, 201, "{run:#}");
    let (status, claim) = post_as(
        &app,
        RUNNER_TOKEN,
        "/sessions/claim",
        json!({ "machineId": reg["machineId"] }),
    )
    .await;
    assert_eq!(status, 200, "{claim:#}");
    let session = &claim["session"];
    assert_eq!(session["repositories"].as_array().unwrap().len(), 2);
    assert!(session["packet"]["instructions"].get("workingDirectory").is_none());
    assert_eq!(
        session["argv"],
        json!(["claude", ".forge/packet.json", ".forge/result.json", "."])
    );
}
