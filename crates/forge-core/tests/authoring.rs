mod common;

use axum::{Json, Router, body::Body, routing::post};
use common::*;
use forge_core::server::{self, Config, Options};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

const REVIEW: &str = "---\nname: migrations\ndescription: Check migrations.\n---\nCheck migration ordering.";
const BLUEPRINT: &str = r#"worker: planner
start:
  to: plan
stages:
  plan:
    worker: planner
    prompt:
      file: stages/plan.md
    to: review
  review:
    worker: reviewer
    prompt:
      file: stages/review.md
    to: end
"#;

async fn model(replies: Vec<Value>) -> (Options, tokio::task::JoinHandle<()>) {
    install_tls_provider();
    let replies = Arc::new(Mutex::new(VecDeque::from(replies)));
    let app = Router::new().route(
        "/chat/completions",
        post(move |Json(request): Json<Value>| {
            let replies = replies.clone();
            async move {
                assert_eq!(request["model"], "test-author");
                let context: Value = serde_json::from_str(request["messages"][1]["content"].as_str().unwrap()).unwrap();
                assert!(context["factoryFiles"].is_object());
                assert!(!context["factoryFiles"].as_object().unwrap().contains_key("factory"));
                if context["intent"] == "Refine the skill" {
                    assert!(
                        context["previousEdits"]
                            .as_array()
                            .is_some_and(|edits| !edits.is_empty())
                    );
                }
                let draft = replies.lock().unwrap().pop_front().expect("mock proposal");
                Json(json!({ "choices": [{ "message": { "content": draft.to_string() } }] }))
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/chat/completions", listener.local_addr().unwrap());
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (
        Options {
            secrets: Arc::new(move |name| match name {
                "FORGE_AUTHORING_URL" => Some(url.clone()),
                "FORGE_AUTHORING_MODEL" => Some("test-author".into()),
                _ => None,
            }),
            ..Options::default()
        },
        task,
    )
}

async fn send_as(app: &Router, token: &str, method: &str, path: &str, value: Value) -> (u16, Value) {
    let (response, json) = send_json(
        app,
        request(method, path)
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(Body::from(value.to_string()))
            .unwrap(),
    )
    .await;
    (response.status().as_u16(), json)
}

async fn generate(app: &Router, body: Value) -> Value {
    let (status, draft) = send_as(app, TOKEN, "POST", "/factory-drafts", body).await;
    assert_eq!(status, 200, "{draft:#}");
    assert_matches_schema("FactoryDraft", &draft);
    draft
}

async fn apply(app: &Router, draft: &Value) -> (u16, Value) {
    send_as(
        app,
        TOKEN,
        "POST",
        &format!("/factory-drafts/{}/apply", draft["id"].as_str().unwrap()),
        Value::Null,
    )
    .await
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test]
async fn creates_and_updates_a_managed_factory_with_reviewed_revisions() {
    let edits = json!([
        { "resource": "blueprint", "content": BLUEPRINT },
        { "resource": "workers/reviewer", "content": "---\nworkerRole: review\ndescription: Reviews the plan.\n---\nReview the plan.\n" },
        { "resource": "prompts/stages/review.md", "content": "Check the plan and report findings.\n" },
        { "resource": "workers/reviewer/skills/migrations", "content": REVIEW },
    ]);
    let (options, server) = model(vec![
        json!({ "edits": [{ "resource": "skills/planning", "content": "---\nname: planning\ndescription: Plan carefully.\n---\nList dependencies.\n" }] }),
        json!({ "edits": edits }),
        json!({ "edits": edits }),
        json!({ "edits": [{ "resource": "blueprint", "content": BLUEPRINT.replace("stages/review.md", "stages/missing.md") }] }),
    ]).await;
    let temp = tempfile::tempdir().unwrap();
    let checkout = temp.path().join("checkout");
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../templates/local"),
        &checkout,
    );
    let db_path = temp.path().join("forge.sqlite");
    let config = Config::build(None, None, db_path.to_str(), checkout.to_str(), None, None).unwrap();
    let state = state_on(config, &checkout, options);
    state
        .db()
        .put_executor("claude-code", &["claude".to_string()], "test")
        .unwrap();
    let app = server::app(state.clone());

    let target = temp.path().join("factories/payments");
    let creation = generate(
        &app,
        json!({ "factory": "payments", "name": "Payments", "intent": "Create a planner" }),
    )
    .await;
    assert_eq!(creation["mode"], "apply");
    assert_eq!(creation["valid"], true, "{creation:#}");
    assert!(creation["patch"].as_str().unwrap().contains("+++ b/factory.yaml"));
    assert!(!target.exists());
    assert!(state.db().factory("payments").unwrap().is_none());
    let (status, response) = apply(&app, &creation).await;
    assert_eq!(status, 200, "{response:#}");
    assert_eq!(response["factory"], "payments");
    assert_eq!(
        state.db().factory("payments").unwrap().unwrap().display_name,
        "Payments"
    );
    assert_eq!(apply(&app, &creation).await.0, 404);

    let run_path = "/factories/payments/runs";
    let (status, first_run) = send_as(&app, TOKEN, "POST", run_path, json!({"intent":"Plan a change"})).await;
    assert_eq!(status, 201, "{first_run:#}");
    let previous_hash = &first_run["snapshot"]["hash"];

    let request = json!({ "factory": "payments", "intent": "Add a migration reviewer after planning" });
    let stale = generate(&app, request.clone()).await;
    assert_eq!(stale["valid"], true, "{stale:#}");
    assert_eq!(stale["skills"][0]["workers"], json!(["reviewer"]));
    assert!(!target.join("workers/reviewer").exists());
    fs::write(target.join("stages/plan.md"), "A newer edit.\n").unwrap();
    assert_eq!(apply(&app, &stale).await.0, 412);
    assert!(!target.join("workers/reviewer").exists());

    let current = generate(&app, request).await;
    assert_eq!(current["stages"][1]["name"], "review");
    let (status, response) = apply(&app, &current).await;
    assert_eq!(status, 200, "{response:#}");
    assert_eq!(
        fs::read_to_string(target.join("workers/reviewer/skills/migrations/SKILL.md")).unwrap(),
        REVIEW
    );
    assert_eq!(
        fs::read_to_string(target.join("stages/plan.md")).unwrap(),
        "A newer edit.\n"
    );
    assert!(forge_core::validate::check(&target).report.valid);
    let (status, second_run) = send_as(&app, TOKEN, "POST", run_path, json!({"intent":"Plan a change"})).await;
    assert_eq!(status, 201, "{second_run:#}");
    assert_ne!(second_run["snapshot"]["hash"], *previous_hash);
    let path = format!("{run_path}/{}", first_run["id"].as_str().unwrap());
    let (status, former) = send_as(&app, TOKEN, "GET", &path, Value::Null).await;
    assert_eq!(status, 200, "{former:#}");
    assert_eq!(former["snapshot"]["hash"], *previous_hash);

    let before = fs::read(target.join("factory.yaml")).unwrap();
    let invalid = generate(
        &app,
        json!({ "factory": "payments", "intent": "Change the review prompt" }),
    )
    .await;
    assert_eq!(invalid["valid"], false, "{invalid:#}");
    assert_eq!(apply(&app, &invalid).await.0, 422);
    assert_eq!(fs::read(target.join("factory.yaml")).unwrap(), before);
    server.abort();
}

#[tokio::test]
async fn exports_a_scoped_refined_patch_for_an_imported_factory() {
    let resource = "workers/planner/skills/migrations";
    let refined = format!("{REVIEW}\nCheck for irreversible changes.\n");
    let (options, server) = model(vec![
        json!({ "edits": [{ "resource": resource, "content": REVIEW }] }),
        json!({ "edits": [{ "resource": resource, "content": refined }] }),
        json!({ "edits": [{ "resource": "factory", "content": "broken" }] }),
    ])
    .await;
    let temp = tempfile::tempdir().unwrap();
    let checkout = temp.path().join("checkout");
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../templates/local"),
        &checkout,
    );
    let app = server::app(state_with(&checkout, options));

    let (status, _) = send_as(
        &app,
        RUNNER_TOKEN,
        "POST",
        "/factory-drafts",
        json!({ "factory": "default", "intent": "Add a skill" }),
    )
    .await;
    assert_eq!(status, 401);
    let (status, token) = send_as(
        &app,
        TOKEN,
        "POST",
        "/operator-tokens",
        json!({ "factories": ["default"] }),
    )
    .await;
    assert_eq!(status, 201, "{token:#}");
    let scoped = token["token"].as_str().unwrap();
    let (status, _) = send_as(
        &app,
        scoped,
        "POST",
        "/factory-drafts",
        json!({ "factory": "new", "name": "New", "intent": "Create a factory" }),
    )
    .await;
    assert_eq!(status, 403);
    let (status, _) = send_as(
        &app,
        scoped,
        "POST",
        "/factory-drafts",
        json!({ "factory": "elsewhere", "intent": "Draft a skill" }),
    )
    .await;
    assert_eq!(status, 404);

    let draft = generate(
        &app,
        json!({ "factory": "default", "intent": "Draft a skill", "scope": resource }),
    )
    .await;
    assert_eq!(draft["valid"], true, "{draft:#}");
    assert_eq!(draft["mode"], "patch");
    let path = format!("/factory-drafts/{}/apply", draft["id"].as_str().unwrap());
    let (status, _) = send_as(&app, scoped, "POST", &path, Value::Null).await;
    assert_eq!(status, 404);
    let next = generate(
        &app,
        json!({
            "factory": "default", "intent": "Refine the skill", "scope": resource, "previousDraft": draft["id"]
        }),
    )
    .await;
    assert_ne!(next["id"], draft["id"]);
    assert_eq!(next["skills"][0]["workers"], json!(["planner"]));
    assert_eq!(apply(&app, &next).await.0, 409);
    let path = checkout.join("workers/planner/skills/migrations/SKILL.md");
    assert!(!path.exists());

    let mut git = Command::new("git")
        .current_dir(&checkout)
        .args(["apply", "--check", "-"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    git.stdin
        .take()
        .unwrap()
        .write_all(next["patch"].as_str().unwrap().as_bytes())
        .unwrap();
    assert!(git.wait().unwrap().success());
    assert!(!path.exists());

    let (status, _) = send_as(
        &app,
        TOKEN,
        "POST",
        "/factory-drafts",
        json!({"factory": "default", "intent": "Change settings"}),
    )
    .await;
    assert_eq!(status, 400);
    server.abort();
}
