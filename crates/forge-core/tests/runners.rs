//! Phase 3 done-when checks on the API: runner endpoints and their tokens, claims for a named
//! runner, `preparing` and `running`, two runners with one name, and a provider that cannot run
//! a runner file. The container side is in `forge-cli/tests/docker.rs`.

mod common;

use axum::Router;
use axum::body::Body;
use common::*;
use forge_core::server::{self, AppState, Options};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/spec-driven")
}

async fn call(app: &Router, method: &str, token: &str, uri: &str, body: Option<Value>) -> (u16, Value, String) {
    let mut req = request(method, uri).header("authorization", format!("Bearer {token}"));
    let body = match body {
        Some(b) => {
            req = req.header("content-type", "application/json");
            Body::from(b.to_string())
        }
        None => Body::empty(),
    };
    let (resp, v) = send_json(app, req.body(body).unwrap()).await;
    let cache = resp
        .headers()
        .get("cache-control")
        .map(|h| h.to_str().unwrap().to_string())
        .unwrap_or_default();
    (resp.status().as_u16(), v, cache)
}

struct Forge {
    _dir: tempfile::TempDir,
    state: Arc<AppState>,
    app: Router,
}

impl Forge {
    async fn with(edit: impl FnOnce(&Path)) -> Forge {
        let dir = tempfile::tempdir().unwrap();
        copy_tree(&example(), dir.path());
        edit(dir.path());
        let state = state_with(
            dir.path(),
            Options {
                lease_seconds: 60,
                secrets: Arc::new(|_: &str| Some("value".to_string())),
                ..Options::default()
            },
        );
        let argv = vec!["claude".to_string(), "--result".to_string(), "{result}".to_string()];
        state.db().put_executor("claude-code", &argv, "test").unwrap();
        let app = server::app(state.clone());
        Forge { _dir: dir, state, app }
    }

    /// `forge runner token <name>`.
    async fn endpoint(&self, name: &str, provider: &str) -> String {
        let (status, body, cache) = call(
            &self.app,
            "PUT",
            TOKEN,
            &format!("/factories/default/runner-endpoints/{name}"),
            Some(json!({ "provider": provider, "rotateToken": true })),
        )
        .await;
        assert_eq!(status, 200, "{body:#}");
        assert_matches_schema("RunnerEndpointToken", &body);
        assert_eq!(cache, "no-store");
        body["token"].as_str().unwrap().to_string()
    }

    async fn register(&self, token: &str, machine: &str, names: &[&str], provider: &str) -> (u16, Value) {
        let (s, b, _) = call(
            &self.app,
            "POST",
            token,
            "/runners/register",
            Some(json!({ "machine": machine, "names": names, "provider": provider })),
        )
        .await;
        (s, b)
    }

    async fn machine(&self, token: &str, machine: &str, names: &[&str], provider: &str) -> String {
        let (s, b) = self.register(token, machine, names, provider).await;
        assert_eq!(s, 200, "{b:#}");
        b["machineId"].as_str().unwrap().to_string()
    }

    async fn claim(&self, token: &str, machine: &str) -> (u16, Value) {
        let (s, b, _) = call(
            &self.app,
            "POST",
            token,
            "/sessions/claim",
            Some(json!({ "machineId": machine })),
        )
        .await;
        (s, b)
    }

    async fn start(&self) -> String {
        let (s, run, _) = call(
            &self.app,
            "POST",
            TOKEN,
            "/factories/default/runs",
            Some(json!({ "intent": "Add --dry-run" })),
        )
        .await;
        assert_eq!(s, 201, "{run:#}");
        run["id"].as_str().unwrap().to_string()
    }

    async fn run(&self, id: &str) -> Value {
        let (s, run, _) = call(&self.app, "GET", TOKEN, &format!("/factories/default/runs/{id}"), None).await;
        assert_eq!(s, 200, "{run:#}");
        assert_matches_schema("Run", &run);
        run
    }

    async fn post(&self, token: &str, uri: &str, body: Value) -> (u16, Value) {
        let (s, b, _) = call(&self.app, "POST", token, uri, Some(body)).await;
        (s, b)
    }
}

#[tokio::test]
async fn the_example_runs_its_workers_on_the_linux_runner() {
    let f = Forge::with(|_| {}).await;
    let (s, report, _) = call(&f.app, "POST", TOKEN, "/factories/default/validate", None).await;
    assert_eq!(s, 200);
    assert_eq!(report["valid"], true, "{report:#}");
    let id = f.start().await;
    let run = f.run(&id).await;
    assert_eq!(run["sessions"][0]["runner"], "linux", "{run:#}");
}

#[tokio::test]
async fn runner_endpoints_bind_one_token_to_one_name() {
    let f = Forge::with(|_| {}).await;
    // Only the operator configures endpoints.
    let (s, _, _) = call(
        &f.app,
        "PUT",
        RUNNER_TOKEN,
        "/factories/default/runner-endpoints/linux",
        Some(json!({ "provider": "docker" })),
    )
    .await;
    assert_eq!(s, 401);
    // `host` stays a host endpoint; names are plain.
    let (s, b, _) = call(
        &f.app,
        "PUT",
        TOKEN,
        "/factories/default/runner-endpoints/host",
        Some(json!({ "provider": "docker" })),
    )
    .await;
    assert_eq!(s, 422, "{b:#}");
    let (s, _, _) = call(
        &f.app,
        "PUT",
        TOKEN,
        "/factories/default/runner-endpoints/.hidden",
        Some(json!({ "provider": "docker" })),
    )
    .await;
    assert_eq!(s, 400);
    let (s, _, _) = call(
        &f.app,
        "PUT",
        TOKEN,
        "/factories/default/runner-endpoints/linux",
        Some(json!({ "provider": "k8s" })),
    )
    .await;
    assert_eq!(s, 400);
    // A name with no runner file is allowed, with a warning.
    let (s, b, _) = call(
        &f.app,
        "PUT",
        TOKEN,
        "/factories/default/runner-endpoints/gpu",
        Some(json!({ "provider": "docker" })),
    )
    .await;
    assert_eq!(s, 200);
    assert_eq!(b["runnerFile"], false);
    assert!(b["warning"].as_str().unwrap().contains("runners/gpu.yaml"));

    let old = f.endpoint("linux", "docker").await;
    let linux = f.endpoint("linux", "docker").await;
    assert_ne!(old, linux);
    // A new token replaces the old one.
    assert_eq!(f.register(&old, "box", &["linux"], "docker").await.0, 401);
    // The linux token registers for linux only, with the endpoint's provider.
    assert_eq!(f.register(&linux, "box", &["host"], "docker").await.0, 403);
    assert_eq!(f.register(&linux, "box", &["linux"], "host").await.0, 422);
    assert_eq!(f.register(RUNNER_TOKEN, "box", &["linux"], "host").await.0, 403);
    let docker = f.machine(&linux, "box", &["linux"], "docker").await;
    let host = f.machine(RUNNER_TOKEN, "box", &["host"], "host").await;

    let id = f.start().await;
    // The host runner never sees a linux session, and the linux token cannot claim for a
    // machine the host token registered.
    assert_eq!(f.claim(RUNNER_TOKEN, &host).await.1["claimed"], false);
    assert_eq!(f.claim(&linux, &host).await.0, 403);
    assert_eq!(f.claim(RUNNER_TOKEN, &docker).await.0, 403);
    let (s, c) = f.claim(&linux, &docker).await;
    assert_eq!(s, 200, "{c:#}");
    assert_matches_schema("ClaimResponse", &c);
    assert_eq!(c["session"]["runner"]["name"], "linux");
    assert_eq!(
        c["session"]["runner"]["spec"]["platform"]["linux"]["dockerImage"],
        "node:22-bookworm"
    );
    assert_eq!(c["session"]["packet"]["runner"], "linux");

    let (s, list, _) = call(&f.app, "GET", TOKEN, "/runners", None).await;
    assert_eq!(s, 200);
    assert_matches_schema("RunnerList", &list);
    let ep = list["endpoints"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == "linux")
        .unwrap();
    assert_eq!(ep["provider"], "docker");
    assert!(!list.to_string().contains(&linux), "the token is never shown again");
    let run = f.run(&id).await;
    assert_eq!(run["sessions"][0]["status"], "preparing");
}

#[tokio::test]
async fn a_session_is_preparing_then_running_and_its_log_reads_while_it_runs() {
    let f = Forge::with(|_| {}).await;
    let linux = f.endpoint("linux", "docker").await;
    let m = f.machine(&linux, "box", &["linux"], "docker").await;
    let id = f.start().await;
    let (_, c) = f.claim(&linux, &m).await;
    let s = &c["session"];
    let sid = s["sessionId"].as_str().unwrap();
    let lease = s["leaseId"].as_str().unwrap();

    let run = f.run(&id).await;
    let view = &run["sessions"][0];
    assert_eq!(view["status"], "preparing", "{view:#}");
    assert!(view["claimedAt"].is_string());
    assert!(view.get("startedAt").is_none());

    // A heartbeat while preparing keeps it preparing.
    let (st, l) = f
        .post(
            &linux,
            &format!("/sessions/{sid}/heartbeat"),
            json!({ "leaseId": lease }),
        )
        .await;
    assert_eq!(st, 200, "{l:#}");
    assert_matches_schema("Lease", &l);
    assert_eq!(l["status"], "preparing");
    // Only `running` is a status a runner reports.
    let (st, _) = f
        .post(
            &linux,
            &format!("/sessions/{sid}/heartbeat"),
            json!({ "leaseId": lease, "status": "finished" }),
        )
        .await;
    assert_eq!(st, 400);
    let placement = json!({ "provider": "docker", "image": "node:22-bookworm", "imageDigest": "node@sha256:abc" });
    let (st, l) = f
        .post(
            &linux,
            &format!("/sessions/{sid}/heartbeat"),
            json!({ "leaseId": lease, "status": "running", "placement": placement }),
        )
        .await;
    assert_eq!(st, 200);
    assert_eq!(l["status"], "running");
    let (st, _) = f
        .post(
            &linux,
            &format!("/sessions/{sid}/heartbeat"),
            json!({ "leaseId": lease, "placement": { "big": "x".repeat(5000) } }),
        )
        .await;
    assert_eq!(st, 400, "placement is at most 4096 bytes");

    let (st, _) = f
        .post(
            &linux,
            &format!("/sessions/{sid}/log"),
            json!({ "leaseId": lease, "seq": 0, "chunk": "cloning\n" }),
        )
        .await;
    assert_eq!(st, 200);
    let (st, log, _) = call(&f.app, "GET", TOKEN, &format!("/sessions/{sid}/log"), None).await;
    assert_eq!(st, 200);
    assert_matches_schema("SessionLog", &log);
    assert_eq!(log["status"], "running");
    assert_eq!(log["chunks"][0]["text"], "cloning\n");

    let run = f.run(&id).await;
    let view = &run["sessions"][0];
    assert_eq!(view["status"], "running");
    assert!(view["startedAt"].is_string());
    assert_eq!(view["placement"], placement);

    let (st, a) = f
        .post(
            &linux,
            &format!("/sessions/{sid}/result"),
            json!({ "leaseId": lease, "exitCode": 0, "result": { "outputs": "ok", "next": "spec" } }),
        )
        .await;
    assert_eq!(st, 200, "{a:#}");
    let run = f.run(&id).await;
    let intake = run["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["stage"] == "intake")
        .unwrap();
    assert_eq!(intake["status"], "finished");
    assert!(intake["finishedAt"].is_string());
}

#[tokio::test]
async fn two_runners_with_one_name_share_its_sessions_and_a_late_result_gets_409() {
    let f = Forge::with(|_| {}).await;
    let linux = f.endpoint("linux", "docker").await;
    let a = f.machine(&linux, "box-a", &["linux"], "docker").await;
    let b = f.machine(&linux, "box-b", &["linux"], "docker").await;
    assert_ne!(a, b);
    let id = f.start().await;

    // One claim wins.
    let (_, first) = f.claim(&linux, &a).await;
    assert_eq!(first["claimed"], true);
    assert_eq!(f.claim(&linux, &b).await.1["claimed"], false);
    let s = &first["session"];
    let sid = s["sessionId"].as_str().unwrap();

    // box-a misses its heartbeats; the session is ready again and box-b takes it.
    f.state.advance_clock(61_000);
    f.state.tick().unwrap();
    let run = f.run(&id).await;
    assert_eq!(run["sessions"][0]["status"], "ready", "{run:#}");
    let (_, second) = f.claim(&linux, &b).await;
    assert_eq!(second["claimed"], true);
    assert_eq!(second["session"]["sessionId"], sid);
    assert_eq!(second["session"]["attempt"], 2);
    let run = f.run(&id).await;
    assert!(
        run["sessions"][0]["machine"].as_str().unwrap().contains("box-b"),
        "{run:#}"
    );

    // box-a comes back late: its heartbeat and its result get 409.
    let (st, _) = f
        .post(
            &linux,
            &format!("/sessions/{sid}/heartbeat"),
            json!({ "leaseId": s["leaseId"] }),
        )
        .await;
    assert_eq!(st, 409);
    let (st, body) = f
        .post(
            &linux,
            &format!("/sessions/{sid}/result"),
            json!({ "leaseId": s["leaseId"], "exitCode": 0, "result": { "outputs": "LATE", "next": "spec" } }),
        )
        .await;
    assert_eq!(st, 409, "{body:#}");
    assert!(!f.run(&id).await.to_string().contains("LATE"));
    let (st, _) = f
        .post(
            &linux,
            &format!("/sessions/{sid}/result"),
            json!({ "leaseId": second["session"]["leaseId"], "exitCode": 0, "result": { "outputs": "ok", "next": "spec" } }),
        )
        .await;
    assert_eq!(st, 200);
}

#[tokio::test]
async fn a_machine_skips_sessions_for_another_platform_and_takes_the_next() {
    let f = Forge::with(|dir| {
        std::fs::write(
            dir.join("runners/mac.yaml"),
            "platform:\n  os: macos\n  mac:\n    version: \"15\"\n",
        )
        .unwrap();
        let p = dir.join("factory.yaml");
        let text = std::fs::read_to_string(&p).unwrap();
        std::fs::write(&p, text.replace("  runner: linux\n", "  runner: mac\n")).unwrap();
    })
    .await;
    let token = f.endpoint("mac", "host").await;
    // The first run asks for macOS 15; the second run's snapshot says linux.
    let first = f.start().await;
    std::fs::write(
        f._dir.path().join("runners/mac.yaml"),
        "platform:\n  os: linux\n  linux:\n    dockerImage: node:22-bookworm\n",
    )
    .unwrap();
    let second = f.start().await;

    let (s, b, _) = call(
        &f.app,
        "POST",
        &token,
        "/runners/register",
        Some(json!({ "machine": "linux-box", "names": ["mac"], "provider": "host",
                     "capabilities": { "os": "linux", "arch": "x86_64" } })),
    )
    .await;
    assert_eq!(s, 200, "{b:#}");
    let m = b["machineId"].as_str().unwrap().to_string();

    // The macOS session is older, and the linux machine is handed the linux one.
    let (st, c) = f.claim(&token, &m).await;
    assert_eq!(st, 200, "{c:#}");
    assert_eq!(c["session"]["runId"], second.as_str());
    let run = f.run(&first).await;
    assert_eq!(run["sessions"][0]["status"], "ready");
    assert_eq!(run["visits"][0]["attempts"], 0, "no attempt used: {run:#}");
    assert!(run["sessions"][0]["error"].as_str().unwrap().contains("macos"));

    // With only the macOS session left, the claim says why and uses no attempt.
    let (st, p) = f.claim(&token, &m).await;
    assert_eq!(st, 422, "{p:#}");
    assert_eq!(p["type"], "urn:forge:problem:provider-refused");
    assert_eq!(f.run(&first).await["visits"][0]["attempts"], 0);

    // A Mac on 15.2 takes it.
    let (s, b, _) = call(
        &f.app,
        "POST",
        &token,
        "/runners/register",
        Some(json!({ "machine": "mac-mini", "names": ["mac"], "provider": "host",
                     "capabilities": { "os": "macos", "macVersion": "15.2" } })),
    )
    .await;
    assert_eq!(s, 200, "{b:#}");
    let (st, c) = f.claim(&token, b["machineId"].as_str().unwrap()).await;
    assert_eq!(st, 200, "{c:#}");
    assert_eq!(c["session"]["runId"], first.as_str());
}

#[tokio::test]
async fn a_macos_runner_validates_and_the_docker_provider_refuses_it() {
    let f = Forge::with(|dir| {
        std::fs::write(
            dir.join("runners/mac.yaml"),
            "platform:\n  os: macos\n  mac:\n    version: \"15\"\n",
        )
        .unwrap();
        let p = dir.join("factory.yaml");
        let text = std::fs::read_to_string(&p).unwrap();
        std::fs::write(&p, text.replace("  runner: linux\n", "  runner: mac\n")).unwrap();
    })
    .await;
    let (s, report, _) = call(&f.app, "POST", TOKEN, "/factories/default/validate", None).await;
    assert_eq!(s, 200);
    assert_eq!(report["valid"], true, "{report:#}");

    let mac = f.endpoint("mac", "docker").await;
    let m = f.machine(&mac, "box", &["mac"], "docker").await;
    let id = f.start().await;
    let (st, p) = f.claim(&mac, &m).await;
    assert_eq!(st, 422, "{p:#}");
    assert_matches_schema("Problem", &p);
    assert_eq!(p["type"], "urn:forge:problem:provider-refused");
    assert_eq!(p["runner"], "mac");
    assert!(p["detail"].as_str().unwrap().contains("macos"), "{p:#}");

    // Nothing started: the session is still ready, no attempt was used, and it says why.
    let run = f.run(&id).await;
    let view = &run["sessions"][0];
    assert_eq!(view["status"], "ready");
    assert_eq!(run["visits"][0]["attempts"], 0, "{run:#}");
    assert!(view["error"].as_str().unwrap().contains("macos"));
}
