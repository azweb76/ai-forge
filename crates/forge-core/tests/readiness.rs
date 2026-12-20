//! Exercise the operator endpoint against a changing, read-only fake GitHub.
mod common;

use axum::body::Body;
use axum::http::{Method, Uri};
use axum::{Json, Router};
use base64::Engine;
use common::*;
use forge_core::{hosts, server};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const URL: &str = "/factories/default/agent-readiness?host=github.com&owner=acme&name=widgets&worker=foreman";
const FACTORY: &str = r#"schemaVersion: "0.1"
name: Readiness
repositories: [{owner: acme, name: widgets}]
workerDefaults:
  model: default-model
x-forge:
  context: {repositoryRoot: true, skillCatalog: true}
"#;

#[derive(Default)]
struct Hub {
    fixed: bool,
    truncated: bool,
    unreadable: bool,
    calls: Vec<String>,
}

struct Fixture {
    dir: tempfile::TempDir,
    state: Arc<server::AppState>,
    app: Router,
    hub: Arc<Mutex<Hub>>,
}

impl Fixture {
    async fn new() -> Self {
        let hub = Arc::new(Mutex::new(Hub::default()));
        let data = hub.clone();
        let mock = Router::new().fallback(move |method: Method, uri: Uri| {
            let data = data.clone();
            async move {
                let mut h = data.lock().unwrap();
                h.calls.push(format!("{method} {uri}"));
                let tree = "a".repeat(40);
                let blob = "b".repeat(40);
                let revision = if h.fixed { "c" } else { "d" }.repeat(40);
                let guide = "private guidance [design](docs/design.md)";
                let path = uri.path().strip_prefix("/repos/acme/widgets/").unwrap();
                let response = if path == "commits" {
                    json!([{ "sha":revision, "commit":{"tree":{"sha":tree}} }])
                } else if path == format!("git/trees/{tree}") {
                    let mut entries = vec![json!({"path":"AGENTS.md","size":guide.len(),"mode":"100644","sha":blob})];
                    if h.fixed {
                        entries.push(json!({"path":"docs/design.md","size":30,"mode":"100644","sha":"e".repeat(40)}));
                    }
                    json!({"tree":entries,"truncated":h.truncated})
                } else if path == format!("git/blobs/{blob}") {
                    let body = if h.unreadable { "partial" } else { guide };
                    json!({"encoding":"base64","sha":blob,"content":base64::engine::general_purpose::STANDARD.encode(body)})
                } else {
                    panic!("Unexpected host request {uri}");
                };
                Json(response)
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, mock).await.unwrap() });
        let dir = tempfile::tempdir().unwrap();
        copy_tree(&fixtures().join("valid/minimal"), dir.path());
        std::fs::write(dir.path().join("factory.yaml"), FACTORY).unwrap();
        let state = state(dir.path());
        let spec = serde_json::from_value(json!({"kind":"github","apiUrl":format!("http://{addr}")})).unwrap();
        hosts::put(state.db().conn_ref(), "github.com", &spec, 0).unwrap();
        state
            .db()
            .put_executor("default", &["codex".into(), "exec".into()], "test")
            .unwrap();
        let app = server::app(state.clone());
        Self { dir, state, app, hub }
    }

    async fn check(&self, url: &str, expected: u16) -> Value {
        let (response, report) = send_json(&self.app, authed("GET", url).body(Body::empty()).unwrap()).await;
        assert_eq!(response.status(), expected, "{report:#}");
        if expected == 200 {
            assert_matches_schema("ReadinessReport", &report);
            assert_eq!(response.headers()["cache-control"], "no-store");
            assert!(!report.to_string().contains("private guidance"));
        }
        report
    }
}

#[tokio::test]
async fn readiness_is_pinned_and_rechecked_without_starting_work() {
    let f = Fixture::new().await;
    let url = format!("{URL}&ref=fix%2Fguide");
    let before = f.check(&url, 200).await;
    assert_eq!(before["status"], "fail", "{before:#}");
    assert_eq!(before["harness"], "codex");
    assert!(
        before["checks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == "local-references" && c["status"] == "fail")
    );
    f.hub.lock().unwrap().fixed = true;
    let after = f.check(&url, 200).await;
    assert_eq!(after["status"], "pass", "{after:#}");
    assert_ne!(after["revision"], before["revision"]);
    assert_ne!(after["fingerprint"], before["fingerprint"]);
    assert_eq!(after, f.check(&url, 200).await);
    assert_eq!(f.check(&format!("{url}&budget=1"), 200).await["status"], "fail");
    let calls = &f.hub.lock().unwrap().calls;
    assert_eq!(calls.len(), 12);
    for requests in calls.chunks_exact(3) {
        assert_eq!(
            requests[0],
            "GET /repos/acme/widgets/commits?per_page=1&sha=fix%2Fguide"
        );
        assert_eq!(
            requests[1],
            format!("GET /repos/acme/widgets/git/trees/{}?recursive=1", "a".repeat(40))
        );
        assert_eq!(
            requests[2],
            format!("GET /repos/acme/widgets/git/blobs/{}", "b".repeat(40))
        );
    }
    let runs: i64 = f
        .state
        .db()
        .conn_ref()
        .query_row("SELECT COUNT(*) FROM runs", [], |r| r.get(0))
        .unwrap();
    assert_eq!(runs, 0);
}

#[tokio::test]
async fn readiness_does_not_query_denied_targets_or_invalid_inputs() {
    let f = Fixture::new().await;
    f.check(&URL.replace("widgets", "other"), 422).await;
    f.check(&URL.replace("foreman", "unknown"), 400).await;
    for query in [
        "budget=0",
        "directory=..%2Fsecret",
        "directory=/tmp",
        "budget=1000001",
        "owner=another",
    ] {
        f.check(&format!("{URL}&{query}"), 400).await;
    }
    let (response, _) = send_json(&f.app, request("GET", URL).body(Body::empty()).unwrap()).await;
    assert_eq!(response.status(), 401);
    assert!(f.hub.lock().unwrap().calls.is_empty());
}

#[tokio::test]
async fn readiness_never_approves_partial_reads_or_an_incompatible_launch() {
    let f = Fixture::new().await;
    f.hub.lock().unwrap().fixed = true;
    f.hub.lock().unwrap().truncated = true;
    assert_eq!(f.check(URL, 200).await["status"], "unverified");
    f.hub.lock().unwrap().truncated = false;
    f.hub.lock().unwrap().unreadable = true;
    assert_eq!(f.check(URL, 200).await["status"], "unverified");
    f.hub.lock().unwrap().unreadable = false;
    let config = f.dir.path().join("factory.yaml");
    std::fs::write(
        &config,
        FACTORY.replace("repositoryRoot: true", "repositoryRoot: false"),
    )
    .unwrap();
    assert_eq!(f.check(URL, 200).await["status"], "fail");
    std::fs::write(&config, FACTORY).unwrap();
    f.state
        .db()
        .put_executor("default", &["wrapper".into()], "test")
        .unwrap();
    assert_eq!(f.check(URL, 200).await["status"], "unverified");
}
