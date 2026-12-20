//! Phase 11 done-when checks on the API side: fleet status and health, lists across factories,
//! file delete, executors, secrets, intake, runner endpoints and tokens, forge links and CORS,
//! and the audit log. The browser side is in `apps/console/e2e`.

mod common;

use axum::Router;
use axum::body::Body;
use common::*;
use forge_core::server::{self, AppState, Config, Options};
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

/// Every secret the example names is set, except the ones in `unset`.
fn secrets(unset: &'static [&'static str]) -> server::SecretSource {
    Arc::new(move |n: &str| (!unset.contains(&n)).then(|| "value".to_string()))
}

struct Forge {
    _dirs: Vec<tempfile::TempDir>,
    default: PathBuf,
    state: Arc<AppState>,
    app: Router,
}

impl Forge {
    async fn new() -> Forge {
        Forge::with(&[], None).await
    }

    /// `default` and `payments`, both copies of the example on the host runner, with a forge-wide
    /// `claude-code` executor, a `host` endpoint in each, and secrets `unset` missing.
    async fn with(unset: &'static [&'static str], config: Option<Config>) -> Forge {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        host_example(a.path());
        host_example(b.path());
        let opts = Options {
            lease_seconds: 60,
            secrets: secrets(unset),
            ..Options::default()
        };
        let state = match config {
            Some(c) => state_on(c, a.path(), opts),
            None => state_with(a.path(), opts),
        };
        let argv: Vec<String> = ARGV.iter().map(|s| s.to_string()).collect();
        state.db().put_executor("claude-code", &argv, "test").unwrap();
        let app = server::app(state.clone());
        let f = Forge {
            default: a.path().to_path_buf(),
            _dirs: vec![a, b],
            state,
            app,
        };
        let (status, body) = f
            .call(
                "PUT",
                TOKEN,
                "/factories/payments",
                Some(json!({ "source": f._dirs[1].path() })),
            )
            .await;
        assert_eq!(status, 201, "{body:#}");
        let (status, body) = f
            .call(
                "PUT",
                TOKEN,
                "/factories/payments/runner-endpoints/host",
                Some(json!({ "provider": "host" })),
            )
            .await;
        assert!(status == 200 || status == 201, "{body:#}");
        f
    }

    async fn call(&self, method: &str, token: &str, uri: &str, body: Option<Value>) -> (u16, Value) {
        self.call_with(method, token, uri, body, &[]).await
    }

    async fn call_with(
        &self,
        method: &str,
        token: &str,
        uri: &str,
        body: Option<Value>,
        headers: &[(&str, &str)],
    ) -> (u16, Value) {
        let mut req = request(method, uri).header("authorization", format!("Bearer {token}"));
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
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

    async fn get(&self, uri: &str) -> Value {
        let (status, v) = self.call("GET", TOKEN, uri, None).await;
        assert_eq!(status, 200, "{uri}: {v:#}");
        v
    }

    async fn fleet(&self) -> Value {
        let v = self.get("/fleet").await;
        assert_matches_schema("Fleet", &v);
        v
    }

    fn row<'a>(fleet: &'a Value, f: &str) -> &'a Value {
        fleet["factories"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["factory"] == f)
            .unwrap_or_else(|| panic!("no row for {f}: {fleet:#}"))
    }

    /// Starts a run in `factory` and drives it to its freeze gate.
    async fn gated_run(&self, factory: &str, machine: &str, runner: &str) -> String {
        let (status, run) = self
            .call(
                "POST",
                TOKEN,
                &format!("/factories/{factory}/runs"),
                Some(json!({ "intent": "Add a --dry-run flag" })),
            )
            .await;
        assert_eq!(status, 201, "{run:#}");
        let id = run["id"].as_str().unwrap().to_string();
        for (stage, result) in [
            ("intake", json!({ "outputs": "Add --dry-run.", "next": "spec" })),
            ("spec", json!({ "outputs": "SPEC v1" })),
        ] {
            let (status, c) = self
                .call("POST", runner, "/sessions/claim", Some(json!({ "machineId": machine })))
                .await;
            assert_eq!(status, 200, "{c:#}");
            assert_eq!(c["session"]["stage"], stage, "{c:#}");
            let (status, a) = self
                .call(
                    "POST",
                    runner,
                    &format!("/sessions/{}/result", c["session"]["sessionId"].as_str().unwrap()),
                    Some(json!({ "leaseId": c["session"]["leaseId"], "exitCode": 0, "result": result })),
                )
                .await;
            assert_eq!(status, 200, "{a:#}");
        }
        id
    }

    async fn register(&self, token: &str, names: &[&str]) -> String {
        let (status, reg) = self
            .call(
                "POST",
                token,
                "/runners/register",
                Some(json!({ "machine": "test-box", "names": names, "provider": "host" })),
            )
            .await;
        assert_eq!(status, 200, "{reg:#}");
        reg["machineId"].as_str().unwrap().to_string()
    }
}

#[tokio::test]
async fn the_fleet_lists_every_factory_with_health_and_an_operator_sees_only_its_own() {
    let f = Forge::new().await;
    let fleet = f.fleet().await;
    assert_eq!(fleet["admin"], true);
    assert_eq!(fleet["factories"].as_array().unwrap().len(), 2);
    assert_eq!(fleet["forge"]["serverPhase"], 12);
    assert!(fleet["forge"]["builtPhases"].as_array().unwrap().contains(&json!(12)));
    assert!(fleet["forge"]["builtPhases"].as_array().unwrap().contains(&json!(11)));
    assert!(fleet["forge"]["builtPhases"].as_array().unwrap().contains(&json!(10)));
    let row = Forge::row(&fleet, "payments");
    // No machine serves `host` yet, but nothing waits for one, so the factory is healthy.
    assert_eq!(row["health"], "healthy", "{row:#}");
    assert_eq!(row["definition"]["valid"], true);
    assert_eq!(row["runners"]["unserved"], json!(["host"]));
    assert!(fleet["strip"]["operatorTokens"].is_number());

    // An operator token for payments sees only payments.
    let (status, t) = f
        .call(
            "POST",
            TOKEN,
            "/operator-tokens",
            Some(json!({ "factories": ["payments"] })),
        )
        .await;
    assert_eq!(status, 201, "{t:#}");
    let op = t["token"].as_str().unwrap();
    let (status, fleet) = f.call("GET", op, "/fleet", None).await;
    assert_eq!(status, 200);
    assert_eq!(fleet["admin"], false);
    let ids: Vec<&str> = fleet["factories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["factory"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["payments"]);
    assert!(fleet["strip"].get("operatorTokens").is_none());
    let (status, _) = f.call("GET", op, "/factories/default/status", None).await;
    assert_eq!(status, 404);

    // listFactories?status=true carries health.
    let list = f.get("/factories?status=true").await;
    assert_matches_schema("FactoryList", &list);
    assert_eq!(list["factories"][0]["status"]["health"], "healthy");
}

#[tokio::test]
async fn a_factory_that_stops_validating_is_broken_with_the_first_diagnostic() {
    let f = Forge::new().await;
    let path = f.default.join("factory.yaml");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(
        &path,
        text.replace("worker: foreman\n  start:", "worker: nobody\n  start:"),
    )
    .unwrap();
    // The cache is five seconds; a status read after it expires sees the change.
    f.state.advance_clock(6000);
    let fleet = f.fleet().await;
    let row = Forge::row(&fleet, "default");
    assert_eq!(row["health"], "broken", "{row:#}");
    assert_eq!(row["reasons"][0]["code"], "invalid");
    assert!(row["definition"]["firstError"]["message"].is_string());
    // Broken rows sort first.
    assert_eq!(fleet["factories"][0]["factory"], "default");
    assert!(
        fleet["needs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["kind"] == "invalid" && n["factory"] == "default")
    );
}

#[tokio::test]
async fn an_unset_secret_makes_the_factory_broken_and_shows_on_secrets() {
    let f = Forge::with(&["GITHUB_TOKEN"], None).await;
    let s = f.get("/factories/default/secrets").await;
    assert_matches_schema("SecretList", &s);
    let gh = s["secrets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["name"] == "GITHUB_TOKEN")
        .unwrap();
    assert_eq!(gh["allowlisted"], true);
    assert_eq!(gh["set"], false);
    assert!(!gh["problems"].as_array().unwrap().is_empty());
    // Values are never sent.
    assert!(!s.to_string().contains("\"value\""));
    let webhook = s["secrets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["name"] == "GITHUB_WEBHOOK_SECRET")
        .unwrap();
    assert_eq!(webhook["places"][0]["kind"], "provider");
    let fleet = f.fleet().await;
    let row = Forge::row(&fleet, "default");
    assert_eq!(row["health"], "broken");
    assert!(
        row["reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["code"] == "secret-unset" && r["message"].as_str().unwrap().contains("GITHUB_TOKEN"))
    );
}

#[tokio::test]
async fn gates_from_two_factories_show_in_the_fleet_and_in_the_gated_list() {
    let f = Forge::new().await;
    let m1 = f.register(RUNNER_TOKEN, &["host"]).await;
    let r1 = f.gated_run("default", &m1, RUNNER_TOKEN).await;
    // A token for payments/host.
    let (status, ep) = f
        .call(
            "PUT",
            TOKEN,
            "/factories/payments/runner-endpoints/host",
            Some(json!({ "provider": "host", "rotateToken": true })),
        )
        .await;
    assert_eq!(status, 200, "{ep:#}");
    let pay_token = ep["token"].as_str().unwrap().to_string();
    let m2 = f.register(&pay_token, &["host"]).await;
    let r2 = f.gated_run("payments", &m2, &pay_token).await;

    let fleet = f.fleet().await;
    let gates: Vec<&Value> = fleet["needs"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["kind"] == "gate")
        .collect();
    assert_eq!(gates.len(), 2, "{:#}", fleet["needs"]);
    assert!(
        gates
            .iter()
            .any(|g| g["run"] == r2.as_str() && g["factory"] == "payments" && g["gate"] == "freeze")
    );
    assert_eq!(Forge::row(&fleet, "payments")["gates"]["open"], 1);

    let list = f.get("/fleet/runs?status=gated").await;
    assert_matches_schema("RunList", &list);
    let ids: Vec<&str> = list["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&r1.as_str()) && ids.contains(&r2.as_str()), "{list:#}");
    assert_eq!(list["runs"][0]["openGates"][0]["gate"], "freeze");
    let one = f.get("/fleet/runs?status=gated&factory=payments").await;
    assert_eq!(one["runs"].as_array().unwrap().len(), 1);
    let (status, _) = f.call("GET", TOKEN, "/fleet/runs?status=nope", None).await;
    assert_eq!(status, 400);

    // A gate older than the threshold puts the factory in attention.
    f.state.advance_clock(61 * 60 * 1000);
    let fleet = f.fleet().await;
    let row = Forge::row(&fleet, "default");
    assert_eq!(row["health"], "attention", "{row:#}");
    assert!(
        row["reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["code"] == "gate-waiting")
    );

    let detail = f.get("/factories/default/status").await;
    assert_matches_schema("FactoryStatusDetail", &detail);
    assert_eq!(detail["series"].as_array().unwrap().len(), 7);
}

#[tokio::test]
async fn run_lists_page_with_a_cursor() {
    let f = Forge::new().await;
    for i in 0..3 {
        let (status, _) = f
            .call(
                "POST",
                TOKEN,
                "/factories/default/runs",
                Some(json!({ "intent": format!("run {i}") })),
            )
            .await;
        assert_eq!(status, 201);
    }
    let p1 = f.get("/factories/default/runs?limit=2").await;
    assert_eq!(p1["runs"].as_array().unwrap().len(), 2);
    let cursor = p1["nextCursor"].as_str().unwrap();
    let p2 = f.get(&format!("/factories/default/runs?limit=2&cursor={cursor}")).await;
    assert_eq!(p2["runs"].as_array().unwrap().len(), 1);
    assert!(p2.get("nextCursor").is_none());
    assert_eq!(p2["runs"][0]["intent"], "run 0");

    let q = f.get("/fleet/sessions").await;
    assert_matches_schema("QueueList", &q);
    assert_eq!(q["sessions"].as_array().unwrap().len(), 3);
    assert_eq!(q["sessions"][0]["status"], "ready");
    assert_eq!(q["sessions"][0]["endpoint"], "host");
    let q = f.get("/factories/payments/sessions").await;
    assert!(q["sessions"].as_array().unwrap().is_empty());
    // Ready sessions that no machine serves are a "needs a person" item.
    let fleet = f.fleet().await;
    assert!(
        fleet["needs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["kind"] == "unserved-endpoint" && n["endpoint"] == "host")
    );
}

#[tokio::test]
async fn a_worker_created_and_deleted_and_a_worker_a_stage_names_is_kept() {
    let f = Forge::new().await;
    let text = "---\ndescription: Writes release notes.\nworkerRole: custom\n---\nWrite the release notes.\n";
    let (status, w) = f
        .call_with(
            "PUT",
            TOKEN,
            "/factories/default/tree/workers%2Fnotes",
            Some(json!({ "content": text })),
            &[("if-none-match", "*")],
        )
        .await;
    assert_eq!(status, 201, "{w:#}");
    assert!(f.default.join("workers/notes/worker.md").is_file());
    let etag = w["etag"].as_str().unwrap().to_string();

    // A delete needs If-Match, and a current one.
    let (status, _) = f
        .call("DELETE", TOKEN, "/factories/default/tree/workers%2Fnotes", None)
        .await;
    assert_eq!(status, 428);
    let (status, stale) = f
        .call_with(
            "DELETE",
            TOKEN,
            "/factories/default/tree/workers%2Fnotes",
            None,
            &[("if-match", "\"0000\"")],
        )
        .await;
    assert_eq!(status, 412);
    assert_eq!(stale["content"], text);
    let (status, d) = f
        .call_with(
            "DELETE",
            TOKEN,
            "/factories/default/tree/workers%2Fnotes",
            None,
            &[("if-match", &etag)],
        )
        .await;
    assert_eq!(status, 200, "{d:#}");
    assert_matches_schema("FactoryResourceDeleted", &d);
    assert!(
        !f.default.join("workers/notes").exists(),
        "the empty directory goes too"
    );

    // The implementer is named by a stage.
    let view = f.get("/factories/default/tree").await;
    let etag = view["workers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["id"] == "implementer")
        .unwrap()["etag"]
        .as_str()
        .unwrap()
        .to_string();
    let (status, p) = f
        .call_with(
            "DELETE",
            TOKEN,
            "/factories/default/tree/workers%2Fimplementer",
            None,
            &[("if-match", &etag)],
        )
        .await;
    assert_eq!(status, 422, "{p:#}");
    assert!(!p["diagnostics"].as_array().unwrap().is_empty());
    assert!(f.default.join("workers/implementer/worker.md").is_file());
    let (status, _) = f
        .call_with(
            "DELETE",
            TOKEN,
            "/factories/default/tree/factory",
            None,
            &[("if-match", "*")],
        )
        .await;
    assert_eq!(status, 400);
}

#[tokio::test]
async fn executors_show_the_default_and_move_to_the_factory_row_and_back() {
    let f = Forge::new().await;
    let list = f.get("/factories/default/executors").await;
    assert_matches_schema("ExecutorList", &list);
    let cc = list["executors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["harness"] == "claude-code")
        .unwrap()
        .clone();
    assert_eq!(cc["source"], "default");
    assert!(
        cc["usedBy"]
            .as_array()
            .unwrap()
            .iter()
            .any(|u| u == "worker implementer")
    );
    assert!(list["defaults"].is_array(), "the admin sees the forge-wide rows");

    let (status, _) = f
        .call(
            "PUT",
            TOKEN,
            "/factories/default/executors/claude-code",
            Some(json!({ "argv": ["my-claude", "{model}"] })),
        )
        .await;
    assert_eq!(status, 200);
    let list = f.get("/factories/default/executors").await;
    let cc = &list["executors"][0];
    assert_eq!(cc["source"], "factory");
    assert_eq!(cc["argv"][0], "my-claude");
    let (status, _) = f
        .call("DELETE", TOKEN, "/factories/default/executors/claude-code", None)
        .await;
    assert_eq!(status, 200);
    let list = f.get("/factories/default/executors").await;
    assert_eq!(list["executors"][0]["source"], "default");
    let (status, _) = f
        .call("DELETE", TOKEN, "/factories/default/executors/claude-code", None)
        .await;
    assert_eq!(status, 404);

    // The forge-wide default is admin only.
    let (status, row) = f
        .call(
            "PUT",
            TOKEN,
            "/executors/claude-code",
            Some(json!({ "argv": ["claude2", "{model}"] })),
        )
        .await;
    assert_eq!(status, 200, "{row:#}");
    assert_matches_schema("ExecutorRow", &row);
    let (_, t) = f
        .call(
            "POST",
            TOKEN,
            "/operator-tokens",
            Some(json!({ "factories": ["default"] })),
        )
        .await;
    let (status, _) = f
        .call(
            "PUT",
            t["token"].as_str().unwrap(),
            "/executors/claude-code",
            Some(json!({ "argv": ["x"] })),
        )
        .await;
    assert_eq!(status, 403);
}

#[tokio::test]
async fn intake_shows_the_provider_url_and_a_cron_next_fire() {
    let f = Forge::new().await;
    let dir = f.default.join("automations/nightly");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("automation.md"),
        "---\nworker: foreman\ntriggers:\n  - provider: schedule\n    event: cron_fired\n    schedule:\n      cron: \"0 6 * * *\"\n---\nLook for stale pull requests.\n",
    )
    .unwrap();
    let i = f.get("/factories/default/intake").await;
    assert_matches_schema("FactoryIntake", &i);
    let gh = i["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["provider"] == "github")
        .unwrap();
    assert_eq!(
        gh["url"],
        "http://127.0.0.1:8740/factories/default/providers/github/events"
    );
    assert_eq!(gh["secretName"], "GITHUB_WEBHOOK_SECRET");
    assert_eq!(gh["secretSet"], true);
    let sentry = &i["webhooks"][0];
    assert_eq!(sentry["url"], "http://127.0.0.1:8740/factories/default/webhooks/sentry");
    let nightly = i["automations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "nightly")
        .unwrap();
    let next = nightly["triggers"][0]["nextFireAt"].as_str().unwrap();
    assert!(next.ends_with("T06:00:00.000Z"), "{next}");
    assert_eq!(nightly["enabled"], true);
}

#[tokio::test]
async fn runner_endpoints_read_and_delete_and_endpoint_tokens_revoke() {
    let f = Forge::new().await;
    let ep = f.get("/factories/payments/runner-endpoints/host").await;
    assert_matches_schema("RunnerEndpointDetail", &ep);
    assert_eq!(ep["hasToken"], true);
    let token_id = ep["tokenId"].as_str().unwrap().to_string();

    let all = f.get("/runner-tokens?kind=all").await;
    assert_matches_schema("RunnerTokenList", &all);
    assert!(
        all["tokens"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["id"] == token_id.as_str() && t["kind"] == "endpoint")
    );
    let shared = f.get("/runner-tokens").await;
    assert!(shared["tokens"].as_array().unwrap().is_empty());

    // Revoking the default host token stops its runner.
    let def = f.get("/factories/default/runner-endpoints/host").await;
    let (status, _) = f
        .call(
            "DELETE",
            TOKEN,
            &format!("/runner-tokens/{}", def["tokenId"].as_str().unwrap()),
            None,
        )
        .await;
    assert_eq!(status, 200);
    let (status, _) = f
        .call(
            "POST",
            RUNNER_TOKEN,
            "/runners/register",
            Some(json!({ "machine": "m", "names": ["host"], "provider": "host" })),
        )
        .await;
    assert_eq!(status, 401);

    let (status, gone) = f
        .call("DELETE", TOKEN, "/factories/payments/runner-endpoints/host", None)
        .await;
    assert_eq!(status, 200, "{gone:#}");
    let (status, _) = f
        .call("GET", TOKEN, "/factories/payments/runner-endpoints/host", None)
        .await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn forge_links_are_admin_only_https_and_widen_the_console_policy() {
    let f = Forge::new().await;
    let (status, l) = f
        .call(
            "PUT",
            TOKEN,
            "/forge-links/eu",
            Some(json!({ "label": "EU west", "url": "https://forge-eu.example.com/" })),
        )
        .await;
    assert_eq!(status, 201, "{l:#}");
    assert_matches_schema("ForgeLink", &l);
    assert_eq!(l["url"], "https://forge-eu.example.com");
    let (status, _) = f
        .call(
            "PUT",
            TOKEN,
            "/forge-links/eu",
            Some(json!({ "label": "EU", "url": "https://forge-eu.example.com" })),
        )
        .await;
    assert_eq!(status, 200);
    let (status, _) = f
        .call(
            "PUT",
            TOKEN,
            "/forge-links/plain",
            Some(json!({ "label": "x", "url": "http://forge.example.com" })),
        )
        .await;
    assert_eq!(status, 400);
    let (status, _) = f
        .call(
            "PUT",
            TOKEN,
            "/forge-links/local",
            Some(json!({ "label": "x", "url": "http://127.0.0.1:9000" })),
        )
        .await;
    assert_eq!(status, 201);
    let list = f.get("/forge-links").await;
    assert_matches_schema("ForgeLinkList", &list);
    assert_eq!(list["links"].as_array().unwrap().len(), 2);

    let (_, t) = f
        .call(
            "POST",
            TOKEN,
            "/operator-tokens",
            Some(json!({ "factories": ["default"] })),
        )
        .await;
    let op = t["token"].as_str().unwrap();
    let (status, _) = f.call("GET", op, "/forge-links", None).await;
    assert_eq!(status, 200, "an operator reads the links");
    let (status, _) = f
        .call(
            "PUT",
            op,
            "/forge-links/x",
            Some(json!({ "label": "x", "url": "https://x.example" })),
        )
        .await;
    assert_eq!(status, 403);

    let (status, _) = f.call("DELETE", TOKEN, "/forge-links/local", None).await;
    assert_eq!(status, 200);
    let (status, _) = f.call("DELETE", TOKEN, "/forge-links/local", None).await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn console_origins_get_cors_and_others_do_not() {
    let config = Config::build(None, None, None, None, None, None)
        .unwrap()
        .with_console_origins("https://forge.example.com")
        .unwrap();
    let f = Forge::with(&[], Some(config)).await;
    let pre = request("OPTIONS", "/fleet")
        .header("origin", "https://forge.example.com")
        .header("access-control-request-method", "GET")
        .header("access-control-request-headers", "authorization")
        .body(Body::empty())
        .unwrap();
    let (resp, _) = send(&f.app, pre).await;
    assert_eq!(resp.status(), 204);
    assert_eq!(
        resp.headers()["access-control-allow-origin"],
        "https://forge.example.com"
    );
    assert!(resp.headers().get("access-control-allow-credentials").is_none());
    let pre = request("OPTIONS", "/fleet")
        .header("origin", "https://evil.example")
        .header("access-control-request-method", "GET")
        .body(Body::empty())
        .unwrap();
    let (resp, _) = send(&f.app, pre).await;
    assert_eq!(resp.status(), 405);
    assert!(resp.headers().get("access-control-allow-origin").is_none());

    // A write from the listed console passes the Origin and Sec-Fetch-Site checks.
    let (status, _) = f
        .call_with(
            "POST",
            TOKEN,
            "/factories/default/validate",
            None,
            &[
                ("origin", "https://forge.example.com"),
                ("sec-fetch-site", "cross-site"),
            ],
        )
        .await;
    assert_eq!(status, 200);
    let (status, _) = f
        .call_with(
            "POST",
            TOKEN,
            "/factories/default/validate",
            None,
            &[("origin", "https://evil.example"), ("sec-fetch-site", "cross-site")],
        )
        .await;
    assert_eq!(status, 403);
    let req = authed("GET", "/fleet")
        .header("origin", "https://forge.example.com")
        .body(Body::empty())
        .unwrap();
    let (resp, _) = send(&f.app, req).await;
    assert_eq!(
        resp.headers()["access-control-allow-origin"],
        "https://forge.example.com"
    );

    assert!(
        Config::build(None, None, None, None, None, None)
            .unwrap()
            .with_console_origins("*")
            .is_err()
    );
    assert!(
        Config::build(None, None, None, None, None, None)
            .unwrap()
            .with_console_origins("http://forge.example.com")
            .is_err()
    );
}

#[tokio::test]
async fn every_write_is_in_the_audit_log() {
    let f = Forge::new().await;
    let (status, _) = f
        .call(
            "PUT",
            TOKEN,
            "/factories/default/executors/claude-code",
            Some(json!({ "argv": ["c"] })),
        )
        .await;
    assert_eq!(status, 200);
    let (status, _) = f.call("DELETE", TOKEN, "/factories/default/executors/nope", None).await;
    assert_eq!(status, 404);
    let log = f.get("/audit").await;
    assert_matches_schema("AuditList", &log);
    let events = log["events"].as_array().unwrap();
    // Newest first: the refused delete, the executor, then the setup writes.
    assert_eq!(events[0]["operationId"], "deleteExecutor");
    assert_eq!(events[0]["status"], 404);
    assert_eq!(events[1]["operationId"], "putExecutor");
    assert_eq!(events[1]["factory"], "default");
    assert_eq!(events[1]["resource"], "executors/claude-code");
    assert_eq!(events[1]["tokenId"].as_str().unwrap().len(), 12);
    assert!(events.iter().any(|e| e["operationId"] == "putFactory"));
    // Reads are not recorded.
    assert!(!events.iter().any(|e| e["method"] == "GET"));

    // An operator sees its factories' rows only, never forge-wide ones.
    let (_, t) = f
        .call(
            "POST",
            TOKEN,
            "/operator-tokens",
            Some(json!({ "factories": ["payments"] })),
        )
        .await;
    let (status, log) = f.call("GET", t["token"].as_str().unwrap(), "/audit", None).await;
    assert_eq!(status, 200);
    assert!(
        log["events"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["factory"] == "payments"),
        "{log:#}"
    );
    let one = f.get("/audit?factory=default").await;
    assert!(
        one["events"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["factory"] == "default")
    );
    let page = f.get("/audit?limit=1").await;
    assert_eq!(page["events"].as_array().unwrap().len(), 1);
    assert!(page["nextCursor"].is_string());
}

#[tokio::test]
async fn resolved_settings_name_where_each_value_comes_from() {
    let f = Forge::new().await;
    let view = f.get("/factories/default/tree?resolved=true").await;
    assert_matches_schema("FactoryView", &view);
    let w = view["workers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["id"] == "implementer")
        .unwrap();
    assert_eq!(
        w["resolved"]["harness"]["from"], "factory.yaml workerDefaults",
        "{:#}",
        w["resolved"]
    );
    let fleet_row = f.get("/factories/default/status").await;
    assert_eq!(fleet_row["thresholds"]["gateMinutes"], 60);
}
