//! Phase 4b done-when checks: one forge, several factories.

mod common;

#[tokio::test]
async fn adding_without_a_source_creates_a_subdirectory_beside_the_database() {
    let temp = tempfile::tempdir().unwrap();
    let base = forge_core::factories::absolute(temp.path());
    let existing = base.join("existing");
    std::fs::create_dir(&existing).unwrap();
    let db = base.join("forge.sqlite");
    let config = server::Config::build(None, None, db.to_str(), None, None, None).unwrap();
    let state = state_on(config, &existing, server::Options::default());
    let app = server::app(state);
    let add = |id: &'static str| {
        let uri = format!("/factories/{id}");
        let request = authed("PUT", &uri)
            .header("content-type", "application/json")
            .body(Body::from("{}"))
            .unwrap();
        send_json(&app, request)
    };
    let (response, factory) = add("planning").await;
    assert_eq!(response.status(), 201, "{factory}");
    let location = base.join("factories/planning");
    assert_eq!(factory["source"], location.to_str().unwrap());
    assert!(location.is_dir());
    std::fs::write(location.join("existing.txt"), "keep this").unwrap();
    assert_eq!(add("planning").await.0.status(), 409);
    assert_eq!(
        std::fs::read_to_string(location.join("existing.txt")).unwrap(),
        "keep this"
    );

    let occupied = base.join("factories/occupied");
    std::fs::create_dir(&occupied).unwrap();
    assert_eq!(add("occupied").await.0.status(), 409);
    assert!(occupied.is_dir());
}

use axum::Router;
use axum::body::Body;
use common::*;
use forge_core::db::Db;
use forge_core::server::{self, AppState, Options};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/spec-driven")
}

/// A copy of the example that runs on the `host` runner.
fn host_example(to: &Path) {
    copy_tree(&example(), to);
    let f = to.join("factory.yaml");
    let text = std::fs::read_to_string(&f).unwrap();
    std::fs::write(&f, text.replace("\n  runner: linux\n", "\n")).unwrap();
}

const ARGV: &[&str] = &["claude", "--model", "{model}", "--result", "{result}"];

struct Forge {
    _dirs: Vec<tempfile::TempDir>,
    /// The directory of `payments`, added with putFactory.
    payments: PathBuf,
    _state: Arc<AppState>,
    app: Router,
}

impl Forge {
    /// `default` and `payments`, both copies of the example on the host runner, with a forge-wide
    /// `claude-code` executor.
    async fn new() -> Forge {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        host_example(a.path());
        host_example(b.path());
        let state = state_with(
            a.path(),
            Options {
                lease_seconds: 60,
                secrets: Arc::new(|_: &str| Some("value".to_string())),
                ..Options::default()
            },
        );
        let argv: Vec<String> = ARGV.iter().map(|s| s.to_string()).collect();
        state.db().put_executor("claude-code", &argv, "test").unwrap();
        let app = server::app(state.clone());
        let payments = b.path().to_path_buf();
        let f = Forge {
            _dirs: vec![a, b],
            payments,
            _state: state,
            app,
        };
        let (status, body) = f
            .put(TOKEN, "/factories/payments", json!({ "source": f.payments }))
            .await;
        assert_eq!(status, 201, "{body:#}");
        assert_matches_schema("FactoryRecord", &body);
        f
    }

    async fn call(&self, method: &str, token: &str, uri: &str, body: Option<Value>) -> (u16, Value) {
        let mut req = request(method, uri).header("authorization", format!("Bearer {token}"));
        let body = match body {
            Some(b) => {
                req = req.header("content-type", "application/json");
                Body::from(b.to_string())
            }
            None => Body::empty(),
        };
        let (resp, v) = send_json(&self.app, req.body(body).unwrap()).await;
        (resp.status().as_u16(), v)
    }

    async fn get(&self, token: &str, uri: &str) -> (u16, Value) {
        self.call("GET", token, uri, None).await
    }

    async fn post(&self, token: &str, uri: &str, body: Value) -> (u16, Value) {
        self.call("POST", token, uri, Some(body)).await
    }

    async fn put(&self, token: &str, uri: &str, body: Value) -> (u16, Value) {
        self.call("PUT", token, uri, Some(body)).await
    }

    async fn start(&self, factory: &str) -> String {
        let (status, run) = self
            .post(
                TOKEN,
                &format!("/factories/{factory}/runs"),
                json!({ "intent": "add a flag" }),
            )
            .await;
        assert_eq!(status, 201, "{run:#}");
        assert_matches_schema("Run", &run);
        assert_eq!(run["factory"], factory);
        run["id"].as_str().unwrap().to_string()
    }

    /// A new token for `factory/host`, and that endpoint's settings.
    async fn host_endpoint(&self, factory: &str, shared: Option<bool>) -> String {
        let mut b = json!({ "provider": "host", "rotateToken": true });
        if let Some(s) = shared {
            b["shared"] = s.into();
        }
        let (status, t) = self
            .put(TOKEN, &format!("/factories/{factory}/runner-endpoints/host"), b)
            .await;
        assert_eq!(status, 200, "{t:#}");
        assert_matches_schema("RunnerEndpointToken", &t);
        assert_eq!(t["factory"], factory);
        assert_eq!(t["tokenRotated"], true);
        t["token"].as_str().unwrap().to_string()
    }

    async fn register(&self, token: &str, names: &[&str]) -> (String, Value) {
        let (status, reg) = self
            .post(
                token,
                "/runners/register",
                json!({ "machine": format!("box-{}", &token[token.len() - 6..]), "names": names, "provider": "host" }),
            )
            .await;
        assert_eq!(status, 200, "{reg:#}");
        assert_matches_schema("RunnerRegistration", &reg);
        (reg["machineId"].as_str().unwrap().to_string(), reg)
    }

    async fn claim(&self, token: &str, machine: &str) -> Option<Value> {
        let (status, body) = self
            .post(token, "/sessions/claim", json!({ "machineId": machine }))
            .await;
        assert_eq!(status, 200, "{body:#}");
        assert_matches_schema("ClaimResponse", &body);
        body["claimed"].as_bool().unwrap().then(|| body["session"].clone())
    }
}

#[tokio::test]
async fn a_new_factory_needs_no_restart_and_keeps_its_runs_apart() {
    let f = Forge::new().await;
    let (status, list) = f.get(TOKEN, "/factories").await;
    assert_eq!(status, 200);
    assert_matches_schema("FactoryList", &list);
    assert_eq!(list["admin"], true);
    let ids: Vec<&str> = list["factories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["default", "payments"]);

    let run = f.start("payments").await;
    let (_, listed) = f.get(TOKEN, "/factories/payments/runs").await;
    assert_eq!(listed["runs"][0]["id"], run.as_str());
    assert_eq!(listed["runs"][0]["factory"], "payments");
    let (_, listed) = f.get(TOKEN, "/factories/default/runs").await;
    assert!(listed["runs"].as_array().unwrap().is_empty(), "{listed:#}");
    for uri in [
        format!("/factories/default/runs/{run}"),
        "/factories/nope/runs".to_string(),
        "/runs".to_string(),
        format!("/runs/{run}"),
        "/factory".to_string(),
    ] {
        let (status, body) = f.get(TOKEN, &uri).await;
        assert_eq!(status, 404, "{uri}: {body}");
    }
    let (status, _) = f
        .post(TOKEN, &format!("/factories/default/runs/{run}/cancel"), json!({}))
        .await;
    assert_eq!(status, 404);
    let (status, body) = f.get(TOKEN, &format!("/factories/payments/runs/{run}")).await;
    assert_eq!(status, 200, "{body}");

    // A disabled factory takes no new runs; enabling it again does.
    let (status, body) = f
        .put(
            TOKEN,
            "/factories/payments",
            json!({ "source": f.payments, "enabled": false }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["enabled"], false);
    let (status, _) = f
        .post(TOKEN, "/factories/payments/runs", json!({ "intent": "x" }))
        .await;
    assert_eq!(status, 409);
    let (status, _) = f
        .put(
            TOKEN,
            "/factories/payments",
            json!({ "source": f.payments, "enabled": true }),
        )
        .await;
    assert_eq!(status, 200);

    // A factory with a run in progress is not removed; once it is finished, it is.
    let (status, _) = f.call("DELETE", TOKEN, "/factories/payments", None).await;
    assert_eq!(status, 409);
    let (status, _) = f
        .post(TOKEN, &format!("/factories/payments/runs/{run}/cancel"), json!({}))
        .await;
    assert_eq!(status, 200);
    let (status, body) = f.call("DELETE", TOKEN, "/factories/payments", None).await;
    assert_eq!(status, 200, "{body}");
    assert!(body["removedAt"].is_string());
    let (status, _) = f.get(TOKEN, "/factories/payments/runs").await;
    assert_eq!(status, 404);
    let (status, _) = f
        .put(TOKEN, "/factories/payments", json!({ "source": f.payments }))
        .await;
    assert_eq!(status, 409, "a removed id is not reused");
}

#[tokio::test]
async fn a_scoped_operator_token_sees_only_its_factories() {
    let f = Forge::new().await;
    let (status, made) = f
        .post(TOKEN, "/operator-tokens", json!({ "factories": ["payments"] }))
        .await;
    assert_eq!(status, 201, "{made:#}");
    assert_matches_schema("OperatorTokenCreated", &made);
    let op = made["token"].as_str().unwrap().to_string();

    let (status, list) = f.get(&op, "/factories").await;
    assert_eq!(status, 200);
    assert_eq!(list["admin"], false);
    assert_eq!(list["factories"].as_array().unwrap().len(), 1);
    assert_eq!(list["factories"][0]["id"], "payments");

    for (method, uri) in [
        ("GET", "/factories/default/runs"),
        ("POST", "/factories/default/validate"),
        ("GET", "/factories/default/tree"),
        ("GET", "/factories/elsewhere/runs"),
        ("GET", "/runners?factory=default"),
    ] {
        let body = (method == "POST").then(|| json!({}));
        let (status, b) = f.call(method, &op, uri, body).await;
        assert_eq!(status, 404, "{method} {uri}: {b}");
    }
    let run = f.start("default").await;
    let (status, _) = f.get(&op, &format!("/factories/payments/runs/{run}")).await;
    assert_eq!(status, 404);

    let (status, _) = f.post(&op, "/factories/payments/runs", json!({ "intent": "x" })).await;
    assert_eq!(status, 201);
    let (status, _) = f.post(&op, "/factories/payments/validate", json!({})).await;
    assert_eq!(status, 200);
    for (method, uri, body) in [
        ("PUT", "/factories/payments", Some(json!({ "source": f.payments }))),
        ("DELETE", "/factories/payments", None),
        ("GET", "/operator-tokens", None),
        ("POST", "/operator-tokens", Some(json!({ "admin": true }))),
        (
            "POST",
            "/runner-tokens",
            Some(json!({ "endpoints": ["payments/host"] })),
        ),
    ] {
        let (status, b) = f.call(method, &op, uri, body).await;
        assert_eq!(status, 403, "{method} {uri}: {b}");
    }

    // Admin tokens list and revoke operator tokens; the last admin token stays.
    let (status, tokens) = f.get(TOKEN, "/operator-tokens").await;
    assert_eq!(status, 200);
    assert_matches_schema("OperatorTokenList", &tokens);
    assert_eq!(tokens["tokens"].as_array().unwrap().len(), 2);
    let admin_id = forge_core::tokens::hash(TOKEN)[..12].to_string();
    let (status, _) = f
        .call("DELETE", TOKEN, &format!("/operator-tokens/{admin_id}"), None)
        .await;
    assert_eq!(status, 409);
    let id = made["id"].as_str().unwrap();
    let (status, _) = f.call("DELETE", TOKEN, &format!("/operator-tokens/{id}"), None).await;
    assert_eq!(status, 200);
    let (status, _) = f.get(&op, "/factories").await;
    assert_eq!(status, 401);
}

#[tokio::test]
async fn overlapping_factory_directories_are_refused() {
    let f = Forge::new().await;
    let inside = f.payments.join("workers");
    for source in [f.payments.clone(), inside, f.payments.parent().unwrap().to_path_buf()] {
        let (status, body) = f.put(TOKEN, "/factories/other", json!({ "source": source })).await;
        assert_eq!(status, 409, "{}: {body}", source.display());
    }
    let (status, _) = f.put(TOKEN, "/factories/Bad_Id", json!({ "source": "/tmp" })).await;
    assert_eq!(status, 400);
}

#[tokio::test]
async fn the_same_runner_name_in_two_factories_is_two_endpoints() {
    let f = Forge::new().await;
    let token = f.host_endpoint("payments", None).await;
    let (machine, reg) = f.register(&token, &["host"]).await;
    assert_eq!(reg["names"], json!(["payments/host"]));
    // RUNNER_TOKEN is default/host's; it cannot name payments' endpoint.
    let (status, _) = f
        .post(
            RUNNER_TOKEN,
            "/runners/register",
            json!({ "machine": "m", "names": ["payments/host"], "provider": "host" }),
        )
        .await;
    assert_eq!(status, 403);

    f.start("default").await;
    assert!(
        f.claim(&token, &machine).await.is_none(),
        "payments/host claimed a default session"
    );
    let run = f.start("payments").await;
    let s = f.claim(&token, &machine).await.expect("a payments session");
    assert_eq!(s["factory"], "payments");
    assert_eq!(s["runId"], run.as_str());
    // No executor row in payments: the forge-wide default.
    assert_eq!(s["argv"][0], "claude");
    assert_eq!(s["argv"][1], "--model");

    // Its own row wins once set, and default keeps the forge-wide one.
    let (status, e) = f
        .put(
            TOKEN,
            "/factories/payments/executors/claude-code",
            json!({ "argv": ["pay-agent", "{result}"] }),
        )
        .await;
    assert_eq!(status, 200, "{e}");
    assert_matches_schema("Executor", &e);
    f.start("payments").await;
    let s = f.claim(&token, &machine).await.expect("a second payments session");
    assert_eq!(s["argv"][0], "pay-agent");
    let (dm, _) = f.register(RUNNER_TOKEN, &["host"]).await;
    let s = f.claim(RUNNER_TOKEN, &dm).await.expect("the default session");
    assert_eq!(s["factory"], "default");
    assert_eq!(s["argv"][0], "claude");

    let (status, runners) = f.get(TOKEN, "/runners?factory=payments").await;
    assert_eq!(status, 200);
    assert_matches_schema("RunnerList", &runners);
    assert!(
        runners["endpoints"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["factory"] == "payments")
    );
    assert_eq!(runners["machines"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_shared_token_serves_only_shared_endpoints() {
    let f = Forge::new().await;
    let eps = json!({ "endpoints": ["default/host", "payments/host"] });
    let (status, body) = f.post(TOKEN, "/runner-tokens", eps.clone()).await;
    assert_eq!(status, 422, "{body}");

    f.host_endpoint("default", Some(true)).await;
    let own = f.host_endpoint("payments", Some(true)).await;
    let (status, made) = f.post(TOKEN, "/runner-tokens", eps).await;
    assert_eq!(status, 201, "{made:#}");
    assert_matches_schema("RunnerTokenCreated", &made);
    let shared = made["token"].as_str().unwrap().to_string();
    let (machine, reg) = f.register(&shared, &["host"]).await;
    assert_eq!(reg["names"], json!(["default/host", "payments/host"]));

    f.start("default").await;
    f.start("payments").await;
    let a = f.claim(&shared, &machine).await.expect("first");
    let b = f.claim(&shared, &machine).await.expect("second");
    let mut got = vec![a["factory"].as_str().unwrap(), b["factory"].as_str().unwrap()];
    got.sort();
    assert_eq!(got, ["default", "payments"]);

    // Turning `shared` off on payments/host stops the shared token's claims there.
    let (status, t) = f
        .put(
            TOKEN,
            "/factories/payments/runner-endpoints/host",
            json!({ "provider": "host", "shared": false }),
        )
        .await;
    assert_eq!(status, 200);
    assert_eq!(t["shared"], false);
    assert_eq!(t["tokenRotated"], false, "{t:#}");
    assert!(t.get("token").is_none(), "{t:#}");
    f.start("payments").await;
    assert!(f.claim(&shared, &machine).await.is_none());
    // The edit kept payments/host's own token, so its machine still gets the work.
    let (own_machine, _) = f.register(&own, &["host"]).await;
    let s = f
        .claim(&own, &own_machine)
        .await
        .expect("the endpoint's own token still claims");
    assert_eq!(s["factory"], "payments");
    // Asking for a new token stops the old one.
    let fresh = f.host_endpoint("payments", None).await;
    assert_ne!(fresh, own);
    let (status, _) = f
        .post(&own, "/sessions/claim", json!({ "machineId": own_machine }))
        .await;
    assert_eq!(status, 401);
    let (status, _) = f
        .post(TOKEN, "/runner-tokens", json!({ "endpoints": ["payments/host"] }))
        .await;
    assert_eq!(status, 422);

    // An admin lists the shared tokens by id, without the token, and revokes one.
    let (status, list) = f.get(TOKEN, "/runner-tokens").await;
    assert_eq!(status, 200, "{list:#}");
    assert_matches_schema("RunnerTokenList", &list);
    let id = made["id"].as_str().unwrap();
    let t = list["tokens"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == id)
        .expect("the shared token is listed")
        .clone();
    assert_eq!(t["endpoints"], json!([{ "factory": "default", "name": "host" }]));
    assert_eq!(t["provider"], "host");
    assert!(!list.to_string().contains(&shared));
    let (status, _) = f.call("DELETE", TOKEN, "/runner-tokens/abc", None).await;
    assert_eq!(status, 404);
    let (status, gone) = f.call("DELETE", TOKEN, &format!("/runner-tokens/{id}"), None).await;
    assert_eq!(status, 200, "{gone:#}");
    assert_matches_schema("RunnerTokenView", &gone);
    assert!(gone["revokedAt"].is_string());
    let (_, list) = f.get(TOKEN, "/runner-tokens").await;
    assert!(list["tokens"].as_array().unwrap().iter().all(|t| t["id"] != id));
    f.start("default").await;
    let (status, _) = f
        .post(&shared, "/sessions/claim", json!({ "machineId": machine }))
        .await;
    assert_eq!(status, 401);
}

#[test]
fn a_phase_4_snapshot_shared_by_two_roots_gets_a_copy_for_each_factory() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (dir.path().join("a"), dir.path().join("b"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    let (a, b) = (a.to_string_lossy().into_owned(), b.to_string_lossy().into_owned());
    let db_path = dir.path().join("forge.sqlite");
    {
        // Before migration 4 a snapshot was unique by content, so two roots with the same tree
        // shared one row.
        let conn = Db::create_phase_4(&db_path).unwrap();
        conn.execute_batch(&format!(
            "INSERT INTO factory_snapshots (content_hash, root, tree, created_at) VALUES ('same', '{a}', '{{}}', 1);
             INSERT INTO runs (id, snapshot_id, factory_root, intent, status, repositories, max_stage_visits,
                               max_attempts_per_visit, max_wall_clock_minutes, created_at, updated_at, finished_at)
             VALUES ('run_a', 1, '{a}', 'in a', 'done', '[]', 10, 2, 60, 1, 2, 2),
                    ('run_b', 1, '{b}', 'in b', 'done', '[]', 10, 2, 60, 3, 4, 4),
                    ('run_b2', 1, '{b}', 'in b again', 'done', '[]', 10, 2, 60, 5, 6, 6);"
        ))
        .unwrap();
    }
    let mut db = Db::open_with(&db_path, None).unwrap();
    assert_eq!(db.schema_version().unwrap(), 13);
    let rows: Vec<(String, String, String, i64)> = {
        let mut st = db
            .conn()
            .prepare(
                "SELECT r.id, r.factory_id, s.factory_id, s.id FROM runs r
                 JOIN factory_snapshots s ON s.id = r.snapshot_id ORDER BY r.id",
            )
            .unwrap();
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(rows.len(), 3);
    for (run, run_factory, snapshot_factory, _) in &rows {
        assert_eq!(run_factory, snapshot_factory, "{run}: {rows:?}");
    }
    assert_ne!(rows[0].1, rows[1].1, "two roots became two factories: {rows:?}");
    assert_ne!(rows[0].3, rows[1].3, "each factory has its own snapshot row: {rows:?}");
    assert_eq!(rows[1].3, rows[2].3, "runs of one factory share its copy: {rows:?}");
    let hashes: i64 = db
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM factory_snapshots WHERE content_hash = 'same'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(hashes, 2);
}

#[tokio::test]
async fn a_phase_4_database_keeps_its_runs_and_tokens_under_default() {
    let dir = tempfile::tempdir().unwrap();
    host_example(dir.path());
    let root = dir.path().to_string_lossy().into_owned();
    let db_path = dir.path().join("forge.sqlite");
    {
        let conn = Db::create_phase_4(&db_path).unwrap();
        conn.execute(
            "INSERT INTO operator_tokens (token_hash, env_name) VALUES (?1, 'FORGE_TOKEN')",
            [forge_core::tokens::hash(TOKEN)],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO runner_endpoints (name, provider, token_hash, env_name, created_at)
             VALUES ('host', 'host', ?1, 'FORGE_RUNNER_TOKEN', 1)",
            [forge_core::tokens::hash(RUNNER_TOKEN)],
        )
        .unwrap();
        conn.execute_batch(&format!(
            "INSERT INTO factory_snapshots (content_hash, root, tree, created_at) VALUES ('h1', '{root}', '{{}}', 1);
             INSERT INTO runs (id, snapshot_id, factory_root, intent, status, repositories, max_stage_visits,
                               max_attempts_per_visit, max_wall_clock_minutes, created_at, updated_at, finished_at)
             VALUES ('run_old', 1, '{root}', 'from phase 4', 'done', '[]', 10, 2, 60, 1, 2, 2);
             INSERT INTO runner_machines (id, machine, provider, names, token_hash, registered_at, last_seen_at)
             VALUES ('mac_old', 'old-box', 'host', '[\"host\"]', 'x', 1, 1);
             INSERT INTO executors (harness, argv, updated_by, updated_at)
             VALUES ('claude-code', '[\"claude\"]', 'FORGE_EXECUTORS', 1),
                    ('codex', '[\"codex\"]', 'operator token abc', 1);"
        ))
        .unwrap();
    }
    let db = Db::open_with(&db_path, None).unwrap();
    assert_eq!(db.schema_version().unwrap(), 13);
    assert_eq!(db.factories().unwrap().len(), 1);
    assert_eq!(
        db.executors().unwrap().len(),
        1,
        "FORGE_EXECUTORS rows become forge-wide"
    );
    assert_eq!(db.executors_in(Some("default")).unwrap()[0].0, "codex");
    let config = server::Config::build(None, None, None, None, None, None).unwrap();
    let app = server::app(AppState::new(config, db).unwrap());

    let get = |uri: &str| {
        let app = app.clone();
        let uri = uri.to_string();
        async move { send_json(&app, authed("GET", &uri).body(Body::empty()).unwrap()).await }
    };
    let (resp, list) = get("/factories").await;
    assert_eq!(resp.status(), 200);
    assert_eq!(list["admin"], true, "phase 4 operator tokens become admin tokens");
    assert_eq!(list["factories"][0]["id"], "default");
    assert_eq!(
        list["factories"][0]["source"],
        forge_core::factories::absolute(dir.path()).to_string_lossy().as_ref()
    );
    let (_, runs) = get("/factories/default/runs").await;
    assert_eq!(runs["runs"][0]["id"], "run_old");
    let (_, runners) = get("/runners").await;
    assert_eq!(runners["machines"][0]["names"], json!(["default/host"]));

    let req = request("POST", "/runners/register")
        .header("authorization", format!("Bearer {RUNNER_TOKEN}"))
        .header("content-type", "application/json")
        .body(Body::from(
            json!({ "machine": "old-box", "names": ["host"], "provider": "host" }).to_string(),
        ))
        .unwrap();
    let (resp, reg) = send_json(&app, req).await;
    assert_eq!(resp.status(), 200, "{reg}");
    assert_eq!(reg["names"], json!(["default/host"]));
}
