//! The HTTP API, driven through the router without a socket.

mod common;

use axum::body::Body;
use common::*;
use forge_core::api_doc;

fn minimal() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    copy_tree(&fixtures().join("valid/minimal"), dir.path());
    dir
}

fn full() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    copy_tree(&fixtures().join("valid/full"), dir.path());
    dir
}

/// A concrete URI for a path template, such as `/runs/x` for `/runs/{runId}`.
fn concrete(path: &str) -> String {
    let mut out = String::new();
    let mut in_param = false;
    for c in path.chars() {
        match c {
            '{' => in_param = true,
            '}' => {
                in_param = false;
                out.push('x');
            }
            _ if in_param => {}
            _ => out.push(c),
        }
    }
    out
}

#[tokio::test]
async fn openapi_json_needs_no_token_and_names_this_server() {
    let dir = minimal();
    let app = app(dir.path());
    let (resp, doc) = send_json(&app, request("GET", "/openapi.json").body(Body::empty()).unwrap()).await;
    assert_eq!(resp.status(), 200);
    assert_eq!(doc["servers"][0]["url"], "http://127.0.0.1:8740");
    assert!(doc["openapi"].as_str().unwrap().starts_with("3.2"));
    assert_eq!(
        doc["paths"]["/factories/{factory}/validate"]["post"]["operationId"],
        "validateFactory"
    );
}

#[tokio::test]
async fn docs_serve_swagger_ui_with_operation_ids() {
    let dir = minimal();
    let app = app(dir.path());
    let (resp, body) = send(&app, request("GET", "/docs").body(Body::empty()).unwrap()).await;
    assert_eq!(resp.status(), 200);
    assert!(
        resp.headers()["content-security-policy"]
            .to_str()
            .unwrap()
            .contains("script-src 'self'")
    );
    let html = String::from_utf8(body).unwrap();
    assert!(html.contains("/docs/swagger-ui-bundle.js"));

    let (resp, body) = send(&app, request("GET", "/docs/init.js").body(Body::empty()).unwrap()).await;
    assert_eq!(resp.status(), 200);
    let init = String::from_utf8(body).unwrap();
    assert!(init.contains("displayOperationId: true"));
    assert!(init.contains("\"/openapi.json\""));

    for asset in ["swagger-ui-bundle.js", "swagger-ui.css", "favicon-32x32.png"] {
        let (resp, body) = send(
            &app,
            request("GET", &format!("/docs/{asset}")).body(Body::empty()).unwrap(),
        )
        .await;
        assert_eq!(resp.status(), 200, "{asset}");
        assert!(body.len() > 100, "{asset}");
    }
    let (resp, _) = send(&app, request("GET", "/docs/../Cargo.toml").body(Body::empty()).unwrap()).await;
    assert_eq!(resp.status(), 404);
}

#[tokio::test]
async fn validate_requires_the_operator_token() {
    let dir = minimal();
    let app = app(dir.path());
    let (resp, body) = send_json(
        &app,
        request("POST", "/factories/default/validate")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(resp.status(), 401);
    assert_eq!(resp.headers()["www-authenticate"], "Bearer");
    assert_eq!(resp.headers()["content-type"], "application/problem+json");
    assert_eq!(body["operationId"], "validateFactory");
    assert_matches_schema("Problem", &body);

    let req = request("POST", "/factories/default/validate")
        .header("authorization", "Bearer forge_op_wrong")
        .body(Body::empty())
        .unwrap();
    let (resp, _) = send(&app, req).await;
    assert_eq!(resp.status(), 401);

    let req = request("POST", "/factories/default/validate")
        .header("authorization", format!("Basic {TOKEN}"))
        .body(Body::empty())
        .unwrap();
    let (resp, _) = send(&app, req).await;
    assert_eq!(resp.status(), 401);
}

#[tokio::test]
async fn validate_reports_a_valid_tree() {
    let dir = full();
    let app = app(dir.path());
    let (resp, report) = send_json(
        &app,
        authed("POST", "/factories/default/validate")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(resp.status(), 200);
    assert_eq!(report["valid"], true, "{report:#}");
    assert_eq!(report["errors"], 0);
    assert_matches_schema("ValidationReport", &report);
}

#[tokio::test]
async fn validate_returns_200_for_an_invalid_tree() {
    let dir = minimal();
    std::fs::write(dir.path().join("factory.yaml"), "schemaVersion: \"0.2\"\n").unwrap();
    let app = app(dir.path());
    let (resp, report) = send_json(
        &app,
        authed("POST", "/factories/default/validate")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(resp.status(), 200);
    assert_eq!(report["valid"], false);
    assert_eq!(report["diagnostics"][0]["rule"], "schema-version");
    assert_matches_schema("ValidationReport", &report);
}

#[tokio::test]
async fn get_factory_returns_the_view_with_an_etag() {
    let dir = full();
    let app = app(dir.path());
    let (resp, view) = send_json(
        &app,
        authed("GET", "/factories/default/tree").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(resp.status(), 200);
    assert_matches_schema("FactoryView", &view);
    let etag = resp.headers()["etag"].to_str().unwrap().to_string();
    assert!(etag.starts_with('"') && etag.ends_with('"'));

    // Workers run from phase 2, so on this server they are active.
    let workers = view["workers"].as_array().unwrap();
    assert!(!workers.is_empty());
    for w in workers {
        assert_eq!(w["execution"]["phase"], 2);
        assert_eq!(w["execution"]["active"], api_doc::built(2));
    }

    let req = authed("GET", "/factories/default/tree")
        .header("if-none-match", &etag)
        .body(Body::empty())
        .unwrap();
    let (resp, body) = send(&app, req).await;
    assert_eq!(resp.status(), 304);
    assert!(body.is_empty());
    assert_eq!(resp.headers()["etag"].to_str().unwrap(), etag);

    // Any change to a file changes the ETag.
    let path = dir.path().join("workers/implementer/worker.md");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, format!("{text}\nOne more line.\n")).unwrap();
    let req = authed("GET", "/factories/default/tree")
        .header("if-none-match", &etag)
        .body(Body::empty())
        .unwrap();
    let (resp, _) = send(&app, req).await;
    assert_eq!(resp.status(), 200);
    assert_ne!(resp.headers()["etag"].to_str().unwrap(), etag);
}

#[tokio::test]
async fn foreign_host_is_misdirected_on_every_route() {
    let dir = minimal();
    let app = app(dir.path());
    for (method, uri) in [
        ("GET", "/openapi.json"),
        ("GET", "/docs"),
        ("POST", "/factories/default/validate"),
        ("GET", "/nope"),
    ] {
        let req = axum::http::Request::builder()
            .method(method)
            .uri(uri)
            .header("host", "evil.example:8740")
            .header("authorization", format!("Bearer {TOKEN}"))
            .body(Body::empty())
            .unwrap();
        let (resp, body) = send_json(&app, req).await;
        assert_eq!(resp.status(), 421, "{method} {uri}");
        assert_matches_schema("Problem", &body);
    }
    // Loopback aliases are fine on the default bind.
    for host in ["localhost:8740", "[::1]:8740", "127.0.0.1:8740"] {
        let req = axum::http::Request::builder()
            .uri("/openapi.json")
            .header("host", host)
            .body(Body::empty())
            .unwrap();
        let (resp, _) = send(&app, req).await;
        assert_eq!(resp.status(), 200, "{host}");
    }
    // The wrong port is a different origin.
    let req = axum::http::Request::builder()
        .uri("/openapi.json")
        .header("host", "127.0.0.1:9999")
        .body(Body::empty())
        .unwrap();
    let (resp, _) = send(&app, req).await;
    assert_eq!(resp.status(), 421);
}

#[tokio::test]
async fn foreign_origin_cannot_change_state() {
    let dir = minimal();
    let app = app(dir.path());
    let req = authed("POST", "/factories/default/validate")
        .header("origin", "http://evil.example")
        .body(Body::empty())
        .unwrap();
    let (resp, body) = send_json(&app, req).await;
    assert_eq!(resp.status(), 403);
    assert_matches_schema("Problem", &body);

    let req = authed("POST", "/factories/default/validate")
        .header("origin", "null")
        .body(Body::empty())
        .unwrap();
    let (resp, _) = send(&app, req).await;
    assert_eq!(resp.status(), 403);

    for origin in ["http://127.0.0.1:8740", "http://localhost:8740"] {
        let req = authed("POST", "/factories/default/validate")
            .header("origin", origin)
            .body(Body::empty())
            .unwrap();
        let (resp, _) = send(&app, req).await;
        assert_eq!(resp.status(), 200, "{origin}");
    }
    // Reads are not state-changing, so Origin is not checked.
    let req = authed("GET", "/factories/default/tree")
        .header("origin", "http://evil.example")
        .body(Body::empty())
        .unwrap();
    let (resp, _) = send(&app, req).await;
    assert_eq!(resp.status(), 200);
}

#[tokio::test]
async fn later_phase_operations_answer_501_with_their_operation_id() {
    let dir = minimal();
    let app = app(dir.path());
    let mut later = 0;
    for op in api_doc::operations().iter().filter(|o| !api_doc::built(o.phase)) {
        later += 1;
        let uri = concrete(&op.path);
        let req = authed(&op.method, &uri)
            .header("content-type", "application/json")
            .body(Body::from("{}"))
            .unwrap();
        let (resp, body) = send_json(&app, req).await;
        assert_eq!(resp.status(), 501, "{} {} ({})", op.method, uri, op.id);
        assert_eq!(body["operationId"], op.id.as_str());
        assert_eq!(body["phase"], op.phase);
        assert_matches_schema("Problem", &body);

        let req = request(&op.method, &uri).body(Body::empty()).unwrap();
        let (resp, _) = send(&app, req).await;
        let expected = if op.needs_credential() { 401 } else { 501 };
        assert_eq!(resp.status(), expected, "{} without a token", op.id);
    }
    // The document may define no operation ahead of its phase. Serve made-up ones through the
    // same dispatch, so the 501 answer is checked either way.
    let _ = later;
    let state = state(dir.path());
    let leak = |id: &str, path: &str, security: Vec<Vec<String>>| -> &'static api_doc::Operation {
        Box::leak(Box::new(api_doc::Operation {
            id: id.into(),
            method: "POST".into(),
            path: path.into(),
            phase: 99,
            security,
        }))
    };
    let operator = leak(
        "startFutureThing",
        "/factories/{factory}/future-things",
        vec![vec!["operatorToken".into()], vec!["runnerToken".into()]],
    );
    let app = forge_core::server::route_one(state.clone(), operator);
    let req = authed("POST", "/factories/default/future-things")
        .body(Body::from("{}"))
        .unwrap();
    let (resp, body) = send_json(&app, req).await;
    assert_eq!(resp.status(), 501, "{body:#}");
    assert_eq!(body["operationId"], "startFutureThing");
    assert_eq!(body["phase"], 99);
    assert!(
        body["detail"].as_str().unwrap().contains("lands in phase 99"),
        "{body:#}"
    );
    assert_matches_schema("Problem", &body);
    // It still wants a credential, and a runner token is no operator's: 401 before 501.
    let req = request("POST", "/factories/default/future-things")
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&app, req).await.0.status(), 401);
    let req = request("POST", "/factories/default/future-things")
        .header("authorization", format!("Bearer {RUNNER_TOKEN}"))
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&app, req).await.0.status(), 401);
    // One that takes no credential answers 501 to anyone.
    let open = leak("getFutureThing", "/future", vec![vec![]]);
    let app = forge_core::server::route_one(state, open);
    let req = request("POST", "/future").body(Body::empty()).unwrap();
    let (resp, body) = send_json(&app, req).await;
    assert_eq!(resp.status(), 501, "{body:#}");
    assert_eq!(body["operationId"], "getFutureThing");
}

#[tokio::test]
async fn unknown_routes_are_problems() {
    let dir = minimal();
    let app = app(dir.path());
    let (resp, body) = send_json(&app, request("GET", "/nope").body(Body::empty()).unwrap()).await;
    assert_eq!(resp.status(), 404);
    assert_eq!(resp.headers()["content-type"], "application/problem+json");
    assert_matches_schema("Problem", &body);
    let (resp, _) = send(
        &app,
        authed("DELETE", "/factories/default/validate")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(resp.status(), 405);
}

#[tokio::test]
async fn responses_carry_nosniff_and_no_store() {
    let dir = minimal();
    let app = app(dir.path());
    let (resp, _) = send(
        &app,
        authed("GET", "/factories/default/tree").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(resp.headers()["x-content-type-options"], "nosniff");
    assert_eq!(resp.headers()["cache-control"], "no-store");
}

#[test]
#[should_panic(expected = "does not match Problem")]
fn the_schema_check_catches_a_bad_body() {
    assert_matches_schema("Problem", &serde_json::json!({ "status": "nope" }));
}
