//! Helpers shared by the integration tests.
#![allow(dead_code)]

use axum::Router;
use axum::body::Body;
use axum::http::{Request, Response};
use forge_core::db::Db;
use forge_core::server::{self, AppState, Config};
use forge_core::{api_doc, tokens};
use http_body_util::BodyExt;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tower::ServiceExt;

pub const TOKEN: &str = "forge_op_test-token-0123456789";
/// The factory [`state`] registers.
pub const DEFAULT: &str = "default";
/// The `host` runner token in [`state`].
pub const RUNNER_TOKEN: &str = "forge_rn_test-token-0123456789";

pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

/// Copies a directory tree.
pub fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// State with `factory` as the factory `default`, on the default loopback config, with an
/// in-memory database, [`TOKEN`] as its admin token and [`RUNNER_TOKEN`] bound to `default/host`.
pub fn state_with(factory: &Path, opts: server::Options) -> Arc<AppState> {
    let config = Config::build(None, None, None, Some(factory.to_str().unwrap()), None, None).unwrap();
    state_on(config, factory, opts)
}

/// As [`state_with`], on `config`.
pub fn state_on(config: Config, factory: &Path, opts: server::Options) -> Arc<AppState> {
    forge_core::schemas::init();
    let mut db = Db::open(Path::new(":memory:")).unwrap();
    server::bootstrap_default(&db, factory).unwrap();
    db.add_operator_token(&tokens::hash(TOKEN), tokens::OPERATOR_ENV)
        .unwrap();
    db.put_runner_endpoint(DEFAULT, "host", "host", &tokens::hash(RUNNER_TOKEN), tokens::RUNNER_ENV)
        .unwrap();
    AppState::with_options(config, db, opts).unwrap()
}

pub fn state(factory: &Path) -> Arc<AppState> {
    state_with(factory, server::Options::default())
}

/// A router serving `factory`; see [`state`].
pub fn app(factory: &Path) -> Router {
    server::app(state(factory))
}

pub fn request(method: &str, uri: &str) -> axum::http::request::Builder {
    Request::builder()
        .method(method)
        .uri(uri)
        .header("host", "127.0.0.1:8740")
}

pub fn authed(method: &str, uri: &str) -> axum::http::request::Builder {
    request(method, uri).header("authorization", format!("Bearer {TOKEN}"))
}

pub async fn send(app: &Router, req: Request<Body>) -> (Response<()>, Vec<u8>) {
    let resp = app.clone().oneshot(req).await.unwrap();
    let (parts, body) = resp.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes().to_vec();
    (Response::from_parts(parts, ()), bytes)
}

pub async fn send_json(app: &Router, req: Request<Body>) -> (Response<()>, Value) {
    let (resp, bytes) = send(app, req).await;
    let v = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (resp, v)
}

/// Asserts that `value` matches `#/components/schemas/<name>` in the OpenAPI document.
pub fn assert_matches_schema(name: &str, value: &Value) {
    let mut root = api_doc::document().clone();
    root["$ref"] = Value::String(format!("#/components/schemas/{name}"));
    let validator = jsonschema::validator_for(&root).expect("schema compiles");
    let errors: Vec<String> = validator
        .iter_errors(value)
        .map(|e| format!("{} at {}", e, e.instance_path()))
        .collect();
    assert!(
        errors.is_empty(),
        "response does not match {name}:\n{}",
        errors.join("\n")
    );
}

/// reqwest is built without a TLS provider; install ring, as `forge` does.
pub fn install_tls_provider() {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
}
