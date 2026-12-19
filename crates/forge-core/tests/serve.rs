//! `forge serve` over a real socket: TLS, the database lock, and operator tokens.

mod common;

use common::*;
use forge_core::db::{Db, DbError};
use forge_core::server::{self, Config, ServeOptions};
use forge_core::tokens;
use std::time::Duration;

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn factory() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    copy_tree(&fixtures().join("valid/minimal"), dir.path());
    dir
}

#[test]
fn a_second_open_of_the_database_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("forge.sqlite");
    let db = Db::open(&path).unwrap();
    assert_eq!(db.schema_version().unwrap(), 13);
    let tables = db.tables().unwrap();
    for t in [
        "operator_tokens",
        "factory_snapshots",
        "runs",
        "stage_visits",
        "gates",
        "sessions",
        "session_logs",
        "runner_endpoints",
        "runner_machines",
        "executors",
        "factories",
        "runner_tokens",
        "runner_token_endpoints",
        "scorer_samples",
        "scores",
        "benchmark_trials",
        "audit_events",
        "forge_links",
        "code_hosts",
        "contributions",
        "factory_changes",
    ] {
        assert!(tables.contains(&t.to_string()), "missing table {t}");
    }
    match Db::open(&path) {
        Err(DbError::Locked(p)) => assert!(p.ends_with("forge.sqlite")),
        Err(e) => panic!("expected Locked, got {e}"),
        Ok(_) => panic!("a second open succeeded"),
    }
    drop(db);
    // Once the first holder closes, the file opens again and migrations do not rerun.
    let db = Db::open(&path).unwrap();
    assert_eq!(db.schema_version().unwrap(), 13);
}

#[test]
fn operator_tokens_rotate() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("forge.sqlite")).unwrap();
    assert!(db.active_operator_tokens().unwrap().is_empty());
    let first = tokens::new_operator_token();
    db.add_operator_token(&tokens::hash(&first), tokens::OPERATOR_ENV)
        .unwrap();
    assert_eq!(
        db.active_operator_tokens()
            .unwrap()
            .iter()
            .map(|t| t.hash.clone())
            .collect::<Vec<_>>(),
        vec![tokens::hash(&first)]
    );
    assert_eq!(db.revoke_operator_tokens().unwrap(), 1);
    assert!(db.active_operator_tokens().unwrap().is_empty());
    // A revoked hash cannot be added back.
    assert!(
        db.add_operator_token(&tokens::hash(&first), tokens::OPERATOR_ENV)
            .is_err()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn serves_over_tls_and_holds_the_database() {
    install_tls_provider();
    let tmp = tempfile::tempdir().unwrap();
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
    let cert_path = tmp.path().join("cert.pem");
    let key_path = tmp.path().join("key.pem");
    std::fs::write(&cert_path, cert.cert.pem()).unwrap();
    std::fs::write(&key_path, cert.signing_key.serialize_pem()).unwrap();

    let db_path = tmp.path().join("forge.sqlite");
    {
        let db = Db::open(&db_path).unwrap();
        db.add_operator_token(&tokens::hash(TOKEN), tokens::OPERATOR_ENV)
            .unwrap();
    }

    let factory = factory();
    let port = free_port();
    let listen = format!("127.0.0.1:{port}");
    let api = format!("https://localhost:{port}");
    let config = Config::build(
        Some(&listen),
        Some(&api),
        Some(db_path.to_str().unwrap()),
        Some(factory.path().to_str().unwrap()),
        Some(cert_path.to_str().unwrap()),
        Some(key_path.to_str().unwrap()),
    )
    .unwrap();
    let server = tokio::spawn(server::serve(
        config,
        ServeOptions {
            rotate_admin_token: false,
            rotate_host_runner_token: false,
            local_runners: None,
        },
    ));

    let client = reqwest::Client::builder()
        .add_root_certificate(reqwest::Certificate::from_pem(cert.cert.pem().as_bytes()).unwrap())
        .resolve("localhost", format!("127.0.0.1:{port}").parse().unwrap())
        .build()
        .unwrap();
    let mut resp = None;
    for _ in 0..100 {
        match client
            .post(format!("{api}/factories/default/validate"))
            .bearer_auth(TOKEN)
            .send()
            .await
        {
            Ok(r) => {
                resp = Some(r);
                break;
            }
            Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    }
    let resp = resp.expect("the server came up");
    assert_eq!(resp.status(), 200);
    let report: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(report["valid"], true, "{report:#}");

    // The running server holds the database.
    assert!(matches!(Db::open(&db_path), Err(DbError::Locked(_))));

    // Plain HTTP on the TLS port does not get an answer.
    let plain = reqwest::Client::new()
        .get(format!("http://127.0.0.1:{port}/openapi.json"))
        .timeout(Duration::from_secs(2))
        .send()
        .await;
    assert!(plain.is_err() || !plain.unwrap().status().is_success());

    server.abort();
}

#[test]
fn non_loopback_needs_tls_and_an_api_url() {
    let err = Config::build(Some("0.0.0.0:8740"), None, None, None, None, None).unwrap_err();
    assert!(err.to_string().contains("FORGE_TLS_CERT"), "{err}");
    let err = Config::build(Some("0.0.0.0:8740"), None, None, None, Some("c"), Some("k")).unwrap_err();
    assert!(err.to_string().contains("FORGE_API"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn rotation_revokes_the_old_token() {
    install_tls_provider();
    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("forge.sqlite");
    {
        let db = Db::open(&db_path).unwrap();
        db.add_operator_token(&tokens::hash(TOKEN), tokens::OPERATOR_ENV)
            .unwrap();
    }
    let factory = factory();
    let port = free_port();
    let listen = format!("127.0.0.1:{port}");
    let config = Config::build(
        Some(&listen),
        None,
        Some(db_path.to_str().unwrap()),
        Some(factory.path().to_str().unwrap()),
        None,
        None,
    )
    .unwrap();
    let server = tokio::spawn(server::serve(
        config,
        ServeOptions {
            rotate_admin_token: true,
            rotate_host_runner_token: false,
            local_runners: None,
        },
    ));
    let client = reqwest::Client::new();
    let mut status = None;
    for _ in 0..100 {
        match client
            .post(format!("http://{listen}/factories/default/validate"))
            .bearer_auth(TOKEN)
            .send()
            .await
        {
            Ok(r) => {
                status = Some(r.status());
                break;
            }
            Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    }
    assert_eq!(status.expect("the server came up"), 401);
    server.abort();
    let _ = server.await;
    drop(client);
    // Connection tasks can hold the server state for a moment after the abort.
    let mut db = None;
    for _ in 0..100 {
        match Db::open(&db_path) {
            Ok(d) => {
                db = Some(d);
                break;
            }
            Err(DbError::Locked(_)) => tokio::time::sleep(Duration::from_millis(50)).await,
            Err(e) => panic!("{e}"),
        }
    }
    // One revoked token and one new one.
    let db = db.expect("the server released the database");
    let active = db.active_operator_tokens().unwrap();
    assert_eq!(active.len(), 1);
    assert_ne!(active[0].hash, tokens::hash(TOKEN));
}
