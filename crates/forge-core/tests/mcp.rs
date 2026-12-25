mod common;

use axum::Router;
use axum::body::Body;
use common::*;
use forge_core::{api_doc, server};
use serde_json::{Value, json};
use std::collections::BTreeSet;

async fn rpc(app: &Router, token: &str, message: Value) -> (u16, Value) {
    let req = request("POST", "/mcp")
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .body(Body::from(message.to_string()))
        .unwrap();
    let (response, body) = send_json(app, req).await;
    (response.status().as_u16(), body)
}

async fn call(app: &Router, token: &str, name: &str, arguments: Value) -> Value {
    let (status, response) = rpc(
        app,
        token,
        json!({
            "jsonrpc": "2.0", "id": "call", "method": "tools/call",
            "params": { "name": name, "arguments": arguments },
        }),
    )
    .await;
    assert_eq!(status, 200, "{response:#}");
    assert_eq!(response["id"], "call");
    response
}

#[tokio::test]
async fn catalog_covers_available_operations_and_uses_the_callers_scope() {
    let dir = tempfile::tempdir().unwrap();
    copy_tree(&fixtures().join("valid/minimal"), dir.path());
    let state = state(dir.path());
    let app = server::app(state.clone());

    let initialize = json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name":"test", "version":"1"}}
    });
    assert_eq!(rpc(&app, RUNNER_TOKEN, initialize.clone()).await.0, 401);
    let (status, response) = rpc(&app, TOKEN, initialize).await;
    assert_eq!(status, 200, "{response:#}");
    assert_eq!(response["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(
        rpc(
            &app,
            TOKEN,
            json!({"jsonrpc":"2.0", "method":"notifications/initialized"})
        )
        .await,
        (202, Value::Null)
    );

    let list = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" });
    let (status, response) = rpc(&app, TOKEN, list.clone()).await;
    assert_eq!(status, 200, "{response:#}");
    let tools = response["result"]["tools"].as_array().unwrap();
    let names: BTreeSet<_> = tools.iter().map(|tool| tool["name"].as_str().unwrap()).collect();
    let handlers = server::handlers();
    let expected: BTreeSet<_> = api_doc::operations()
        .iter()
        .filter(|op| handlers.contains_key(op.id.as_str()) && (op.accepts("operatorToken") || op.accepts("adminToken")))
        .map(|op| op.id.as_str())
        .collect();
    assert_eq!(names, expected);
    for tool in tools {
        assert!(jsonschema::validator_for(&tool["inputSchema"]).is_ok(), "{tool:#}");
    }

    let token = call(
        &app,
        TOKEN,
        "createOperatorToken",
        json!({ "body": { "factories": ["default"] } }),
    )
    .await;
    let scoped = token["result"]["structuredContent"]["body"]["token"]
        .as_str()
        .expect("issued token");
    let (_, response) = rpc(&app, scoped, list).await;
    let scoped_names: BTreeSet<_> = response["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert!(scoped_names.contains("putFactoryResource"));
    assert!(!scoped_names.contains("putFactory"));
    assert_eq!(
        call(&app, scoped, "putFactory", json!({ "factory": "new", "body": {} })).await["error"]["code"],
        -32602
    );
    let other = call(&app, scoped, "getFactory", json!({ "factory": "elsewhere" })).await;
    assert_eq!(other["result"]["structuredContent"]["status"], 404);
}

#[tokio::test]
async fn resource_tools_keep_etags_validation_and_audit() {
    let dir = tempfile::tempdir().unwrap();
    copy_tree(&fixtures().join("valid/minimal"), dir.path());
    let app = app(dir.path());
    let resource = "skills/forge-edit";
    let content = "---\nname: forge-edit\ndescription: Validate the complete factory.\n---\nReview the whole tree.\n";
    let args = json!({
        "factory": "default", "resource": resource, "If-None-Match": "*", "body": { "content": content }
    });
    let write = call(&app, TOKEN, "putFactoryResource", args.clone()).await;
    assert_eq!(write["result"]["structuredContent"]["status"], 201, "{write:#}");
    let etag = write["result"]["structuredContent"]["etag"].as_str().unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("skills/forge-edit/SKILL.md")).unwrap(),
        content
    );
    let duplicate = call(&app, TOKEN, "putFactoryResource", args).await;
    assert_eq!(duplicate["result"]["isError"], true);
    assert_eq!(duplicate["result"]["structuredContent"]["status"], 412);
    let view = call(
        &app,
        TOKEN,
        "getFactory",
        json!({ "factory": "default", "source": true }),
    )
    .await;
    assert!(
        view["result"]["structuredContent"]["body"]["skills"]
            .as_array()
            .unwrap()
            .iter()
            .any(|skill| skill["resource"] == resource && skill["source"] == content)
    );
    let replacement = call(
        &app,
        TOKEN,
        "putFactoryResource",
        json!({
            "factory": "default", "resource": resource, "If-Match": etag,
            "body": { "content": format!("{content}Check the blueprint.\n") }
        }),
    )
    .await;
    assert_eq!(
        replacement["result"]["structuredContent"]["status"], 200,
        "{replacement:#}"
    );
    assert_ne!(replacement["result"]["structuredContent"]["etag"], etag);
    let invalid = call(
        &app,
        TOKEN,
        "putFactoryResource",
        json!({
            "factory": "default", "resource": "workers/foreman", "If-Match": "*",
            "body": { "content": "invalid worker frontmatter" }
        }),
    )
    .await;
    assert_eq!(invalid["result"]["structuredContent"]["status"], 422, "{invalid:#}");
    assert!(
        !invalid["result"]["structuredContent"]["body"]["diagnostics"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let audit = call(&app, TOKEN, "listAuditEvents", json!({ "factory": "default" })).await;
    assert!(audit.to_string().contains("putFactoryResource"), "{audit:#}");
}

#[tokio::test]
async fn modern_discovery_and_origin_checks_use_the_same_endpoint() {
    let app = app(&fixtures().join("valid/minimal"));
    let body = json!({
        "jsonrpc": "2.0", "id": 3, "method": "server/discover",
        "params": { "_meta": {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {},
        } },
    });
    let modern = |method: &str| {
        authed("POST", "/mcp")
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("mcp-protocol-version", "2026-07-28")
            .header("mcp-method", method)
    };
    let (response, result) = send_json(
        &app,
        modern("server/discover").body(Body::from(body.to_string())).unwrap(),
    )
    .await;
    assert_eq!(response.status(), 200, "{result:#}");
    assert_eq!(result["result"]["resultType"], "complete");
    assert_eq!(result["result"]["supportedVersions"][0], "2026-07-28");
    let (response, result) = send_json(&app, modern("tools/list").body(Body::from(body.to_string())).unwrap()).await;
    assert_eq!(response.status(), 400);
    assert_eq!(result["error"]["code"], -32020);
    let mut list = body;
    list["method"] = json!("tools/list");
    let (response, result) = send_json(&app, modern("tools/list").body(Body::from(list.to_string())).unwrap()).await;
    assert_eq!(response.status(), 200);
    assert_eq!(result["result"]["cacheScope"], "private");
    assert_eq!(result["result"]["ttlMs"], 0);
    assert!(!result["result"]["tools"].as_array().unwrap().is_empty());
    for method in ["GET", "POST"] {
        let (response, _) = send(
            &app,
            authed(method, "/mcp")
                .header("origin", "https://foreign.example")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(response.status(), 403);
    }
    let (response, _) = send(&app, authed("GET", "/mcp").body(Body::empty()).unwrap()).await;
    assert_eq!(response.status(), 405);
}
