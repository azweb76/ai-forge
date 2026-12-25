//! Phase 2 done-when checks: runs on `examples/spec-driven`, driven through the API by a fake runner.

mod common;

use axum::Router;
use axum::body::Body;
use common::*;
use forge_core::db::Db;
use forge_core::server::{self, AppState, Options};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const ANTHROPIC: &str = "sk-ant-test-0123456789";
const GITHUB: &str = "ghp_test_abcdefghij";

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/spec-driven")
}

/// Phase 2's checks run on the `host` runner: drop `workerDefaults.runner`.
fn on_host(factory: &Path) {
    let f = factory.join("factory.yaml");
    let text = std::fs::read_to_string(&f).unwrap();
    assert!(text.contains("\n  runner: linux\n"));
    std::fs::write(&f, text.replace("\n  runner: linux\n", "\n")).unwrap();
}

fn secrets() -> server::SecretSource {
    Arc::new(|name: &str| match name {
        "ANTHROPIC_API_KEY" => Some(ANTHROPIC.to_string()),
        "GITHUB_TOKEN" => Some(GITHUB.to_string()),
        _ => None,
    })
}

const ARGV: &[&str] = &[
    "claude",
    "--model",
    "{model}",
    "--effort",
    "{reasoningLevel}",
    "--result",
    "{result}",
];

struct Forge {
    _dir: tempfile::TempDir,
    state: Arc<AppState>,
    app: Router,
    machine: String,
}

impl Forge {
    async fn new() -> Forge {
        Forge::with(|_| {}).await
    }

    /// A copy of the example, edited by `edit`, with a `claude-code` executor and a registered runner.
    async fn with(edit: impl FnOnce(&Path)) -> Forge {
        let dir = tempfile::tempdir().unwrap();
        copy_tree(&example(), dir.path());
        on_host(dir.path());
        edit(dir.path());
        let state = state_with(
            dir.path(),
            Options {
                lease_seconds: 60,
                secrets: secrets(),
                ..Options::default()
            },
        );
        let argv: Vec<String> = ARGV.iter().map(|s| s.to_string()).collect();
        state.db().put_executor("claude-code", &argv, "test").unwrap();
        let app = server::app(state.clone());
        let (resp, reg) = post_as(
            &app,
            RUNNER_TOKEN,
            "/runners/register",
            json!({ "machine": "test-box", "names": ["host"], "provider": "host" }),
        )
        .await;
        assert_eq!(resp, 200, "{reg:#}");
        assert_matches_schema("RunnerRegistration", &reg);
        Forge {
            _dir: dir,
            state,
            app,
            machine: reg["machineId"].as_str().unwrap().to_string(),
        }
    }

    async fn create(&self, intent: &str) -> Value {
        let (status, run) = post_as(&self.app, TOKEN, "/factories/default/runs", json!({ "intent": intent })).await;
        assert_eq!(status, 201, "{run:#}");
        assert_matches_schema("Run", &run);
        run
    }

    async fn run(&self, id: &str) -> Value {
        let (resp, run) = send_json(
            &self.app,
            authed("GET", &format!("/factories/default/runs/{id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(resp.status(), 200, "{run:#}");
        assert_matches_schema("Run", &run);
        run
    }

    /// Claims the next session, or `None`.
    async fn claim(&self) -> Option<Value> {
        let (status, body) = post_as(
            &self.app,
            RUNNER_TOKEN,
            "/sessions/claim",
            json!({ "machineId": self.machine }),
        )
        .await;
        assert_eq!(status, 200, "{body:#}");
        assert_matches_schema("ClaimResponse", &body);
        body["claimed"].as_bool().unwrap().then(|| body["session"].clone())
    }

    /// Claims the next session and checks that it is `kind` on `stage`.
    async fn expect(&self, kind: &str, stage: &str) -> Value {
        let s = self
            .claim()
            .await
            .unwrap_or_else(|| panic!("expected a {kind} session on {stage}"));
        assert_eq!(
            (s["kind"].as_str().unwrap(), s["stage"].as_str().unwrap()),
            (kind, stage),
            "{:#}",
            s["packet"]
        );
        s
    }

    async fn submit_raw(&self, s: &Value, lease: &str, exit: i32, result: Value) -> (u16, Value) {
        let mut body = json!({ "leaseId": lease, "exitCode": exit });
        if !result.is_null() {
            body["result"] = result;
        }
        post_as(
            &self.app,
            RUNNER_TOKEN,
            &format!("/sessions/{}/result", s["sessionId"].as_str().unwrap()),
            body,
        )
        .await
    }

    async fn submit(&self, s: &Value, result: Value) -> Value {
        let (status, body) = self.submit_raw(s, s["leaseId"].as_str().unwrap(), 0, result).await;
        assert_eq!(status, 200, "{body:#}");
        assert_matches_schema("ResultAccepted", &body);
        body
    }

    /// Claims and finishes one session.
    async fn step(&self, kind: &str, stage: &str, result: Value) -> (Value, Value) {
        let s = self.expect(kind, stage).await;
        let a = self.submit(&s, result).await;
        assert_eq!(a["outcome"], "accepted", "{a:#}");
        (s, a)
    }

    async fn answer(&self, run: &str, gate: &str, answer: &str) -> (u16, Value) {
        post_as(
            &self.app,
            TOKEN,
            &format!("/factories/default/runs/{run}/gates/{gate}"),
            json!({ "answer": answer }),
        )
        .await
    }

    /// Drives a fresh run through intake and a spec the person approves, to the plan stage.
    async fn to_plan(&self, intent: &str) -> String {
        let run = self.create(intent).await;
        let id = run["id"].as_str().unwrap().to_string();
        self.step(
            "stage",
            "intake",
            json!({ "outputs": "Add a --dry-run flag.", "next": "spec" }),
        )
        .await;
        self.step(
            "stage",
            "spec",
            json!({ "outputs": "SPEC v1: --dry-run prints and writes nothing." }),
        )
        .await;
        let (status, _) = self.answer(&id, "freeze", "approved").await;
        assert_eq!(status, 200);
        self.step("routing", "spec", json!({ "next": "plan" })).await;
        id
    }
}

async fn post_as(app: &Router, token: &str, uri: &str, body: Value) -> (u16, Value) {
    let req = request("POST", uri)
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let (resp, v) = send_json(app, req).await;
    (resp.status().as_u16(), v)
}

fn stages(run: &Value) -> Vec<String> {
    run["visits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["stage"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn a_run_opens_at_intake_with_the_resolved_worker() {
    let f = Forge::new().await;
    let run = f.create("Add a --dry-run flag to widgets sync.").await;
    assert_eq!(run["status"], "running");
    assert_eq!(stages(&run), ["intake"]);
    assert_eq!(run["visits"][0]["mode"], "inline");
    assert_eq!(run["budget"]["maxStageVisits"], 25);
    assert_eq!(
        run["repositories"],
        json!([{ "codeForge": "github", "host": "github.com", "owner": "acme", "name": "widgets",
                 "path": "repos/acme/widgets", "write": "auto", "policy": "listed",
                 "cloneUrl": "https://github.com/acme/widgets.git" }])
    );
    assert!(run["snapshot"]["hash"].as_str().unwrap().len() == 64);

    let s = f.expect("stage", "intake").await;
    let p = &s["packet"];
    assert_eq!(p["worker"], "foreman");
    assert_eq!(p["executor"], "claude-code");
    assert_eq!(p["harness"]["type"], "claude-code");
    assert_eq!(p["harness"]["model"], "sonnet");
    assert_eq!(
        s["argv"],
        json!([
            "claude",
            "--model",
            "sonnet",
            "--effort",
            "",
            "--result",
            ".forge/result.json"
        ])
    );
    assert_eq!(p["secrets"], json!(["GITHUB_TOKEN", "ANTHROPIC_API_KEY"]));
    assert_eq!(s["secrets"]["GITHUB_TOKEN"], GITHUB);
    assert_eq!(s["missingSecrets"], json!([]));
    let skills: Vec<(&str, &str)> = p["instructions"]["skills"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| (k["name"].as_str().unwrap(), k["scope"].as_str().unwrap()))
        .collect();
    assert_eq!(skills, [("conventional-commits", "factory")]);
    let edges: Vec<&str> = p["edges"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["stage"].as_str().unwrap())
        .collect();
    assert_eq!(edges, ["spec", "end"]);
    assert!(
        p["instructions"]["stage"].as_str().unwrap().len() > 20,
        "the stage prompt file is in the packet"
    );
    assert_eq!(p["materials"]["intent"], "Add a --dry-run flag to widgets sync.");
    let prompt = s["prompt"].as_str().unwrap();
    let materials = prompt.rfind("<materials-").unwrap();
    assert!(prompt[materials..].contains("Add a --dry-run flag"));
    assert!(prompt.find("You are the foreman").unwrap() < materials);

    // The implementer's own skill wins over the factory skill of the same name.
    f.submit(&s, json!({ "outputs": "Add --dry-run.", "next": "spec" }))
        .await;
    f.step("stage", "spec", json!({ "outputs": "SPEC" })).await;
    f.answer(run["id"].as_str().unwrap(), "freeze", "approved").await;
    f.step("routing", "spec", json!({ "next": "plan" })).await;
    let plan = f.expect("stage", "plan").await;
    assert_eq!(plan["packet"]["harness"]["reasoningLevel"], "high");
    assert_eq!(plan["argv"][4], "high");
    f.submit(&plan, json!({ "outputs": "1. flag" })).await;
    let imp = f.expect("stage", "implement").await;
    let skills: Vec<(&str, &str)> = imp["packet"]["instructions"]["skills"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| (k["name"].as_str().unwrap(), k["scope"].as_str().unwrap()))
        .collect();
    assert_eq!(skills, [("conventional-commits", "worker"), ("run-tests", "worker")]);
    assert!(
        imp["packet"]["instructions"]["skills"][0]["content"]
            .as_str()
            .unwrap()
            .contains("Forge-Run")
    );
}

#[tokio::test]
async fn the_audit_packet_has_the_spec_and_diff_but_not_the_transcript() {
    let f = Forge::new().await;
    f.to_plan("Add --dry-run").await;
    f.step("stage", "plan", json!({ "outputs": "1. Add the flag." })).await;
    let imp = f.expect("stage", "implement").await;
    let (status, _) = post_as(
        &f.app,
        RUNNER_TOKEN,
        &format!("/sessions/{}/log", imp["sessionId"].as_str().unwrap()),
        json!({ "leaseId": imp["leaseId"], "seq": 0, "chunk": "TRANSCRIPT: thinking about the flag" }),
    )
    .await;
    assert_eq!(status, 200);
    f.submit(&imp, json!({ "outputs": "DIFF: +  --dry-run" })).await;

    let audit = f.expect("stage", "audit").await;
    let p = &audit["packet"];
    assert_eq!(p["mode"], "child");
    assert_eq!(p["edges"], json!([]), "a child stage does not route");
    let earlier: Vec<(&str, &str)> = p["materials"]["earlierOutputs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| (v["stage"].as_str().unwrap(), v["outputs"].as_str().unwrap()))
        .collect();
    assert!(
        earlier.contains(&("spec", "SPEC v1: --dry-run prints and writes nothing.")),
        "{earlier:?}"
    );
    assert!(earlier.contains(&("implement", "DIFF: +  --dry-run")), "{earlier:?}");
    assert_eq!(p["materials"]["gateAnswers"][0]["answer"], "approved");
    let all = audit.to_string();
    assert!(
        !all.contains("TRANSCRIPT"),
        "the implementer's log reached the audit packet"
    );
    let skills: Vec<&str> = p["instructions"]["skills"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["name"].as_str().unwrap())
        .collect();
    assert_eq!(skills, ["conventional-commits", "review-diff"]);
}

#[tokio::test]
async fn the_spec_gate_holds_the_run_and_its_answer_routes() {
    let f = Forge::new().await;
    let run = f.create("Add --dry-run").await;
    let id = run["id"].as_str().unwrap();
    f.step(
        "stage",
        "intake",
        json!({ "outputs": "Add --dry-run.", "next": "spec" }),
    )
    .await;
    let (_, a) = f.step("stage", "spec", json!({ "outputs": "SPEC v1" })).await;
    assert_eq!(a["runStatus"], "gated");

    let run = f.run(id).await;
    assert_eq!(run["status"], "gated");
    assert_eq!(run["openGates"][0]["name"], "freeze");
    assert_eq!(run["visits"][1]["status"], "gated");
    assert!(run["visits"][1].get("next").is_none(), "no edge was followed");
    assert!(f.claim().await.is_none(), "nothing runs while the gate is open");

    // An unknown gate, and an answer to an open gate on a run that is not gated, are conflicts.
    assert_eq!(f.answer(id, "nope", "approved").await.0, 409);

    // revise routes back to spec.
    let (status, run) = f.answer(id, "freeze", "revise: also cover --quiet").await;
    assert_eq!(status, 200, "{run:#}");
    assert_eq!(run["status"], "running");
    let r = f.expect("routing", "spec").await;
    assert_eq!(r["packet"]["worker"], "foreman");
    assert_eq!(
        r["packet"]["materials"]["gateAnswers"][0]["answer"],
        "revise: also cover --quiet"
    );
    assert_eq!(r["packet"]["materials"]["stageResult"]["outputs"], "SPEC v1");
    assert_eq!(
        r["packet"]["instructions"]["skills"],
        json!([]),
        "routing gets no skills"
    );
    f.submit(&r, json!({ "next": "spec" })).await;
    let spec2 = f.expect("stage", "spec").await;
    assert!(spec2["prompt"].as_str().unwrap().contains("also cover --quiet"));
    f.submit(&spec2, json!({ "outputs": "SPEC v2" })).await;
    assert_eq!(f.answer(id, "freeze", "approved").await.0, 200);
    assert_eq!(
        f.answer(id, "freeze", "approved").await.0,
        409,
        "a second answer to a closed gate"
    );
    f.step("routing", "spec", json!({ "next": "plan" })).await;
    f.expect("stage", "plan").await;

    let run = f.run(id).await;
    assert_eq!(stages(&run), ["intake", "spec", "spec", "plan"]);
    assert_eq!(run["visits"][1]["next"], "spec");
    assert_eq!(run["visits"][2]["next"], "plan");
    let g = &run["visits"][1]["gates"][0];
    assert_eq!(g["answer"], "revise: also cover --quiet");
    // The same id listOperatorTokens and the audit log show for the token.
    let id = &forge_core::tokens::hash(TOKEN)[..12];
    assert_eq!(g["answeredBy"], format!("operator:{id}"));
}

#[tokio::test]
async fn rerun_forks_failed_work_and_resume_preserves_earlier_gate_answers() {
    let f = Forge::with(|root| {
        let path = root.join("factory.yaml");
        let yaml = std::fs::read_to_string(&path).unwrap();
        let before = "        file: stages/plan.md\n      to: implement";
        let after = "        file: stages/plan.md\n      gates:\n        approve-plan:\n          prompt: Approve the plan.\n          outputs: approved\n      to: implement";
        assert!(yaml.contains(before));
        std::fs::write(path, yaml.replace(before, after)).unwrap();
    }).await;
    let original = f.to_plan("Plan a dry-run flag").await;
    let route = format!("/factories/default/runs/{original}/rerun");
    assert_eq!(post_as(&f.app, TOKEN, &route, json!({ "mode": "all" })).await.0, 409);
    for _ in 0..3 {
        let plan = f.expect("stage", "plan").await;
        assert_eq!(
            f.submit_raw(&plan, plan["leaseId"].as_str().unwrap(), 1, json!({}))
                .await
                .0,
            200
        );
    }
    let failed = f.run(&original).await;
    assert_eq!(failed["status"], "failed");
    f.state
        .db()
        .put_executor("claude-code", &["new-claude".into()], "test")
        .unwrap();

    let (status, resumed) = post_as(&f.app, TOKEN, &route, json!({ "mode": "failed" })).await;
    assert_eq!(status, 201, "{resumed:#}");
    assert_ne!(resumed["id"], original);
    assert_eq!(stages(&resumed), ["intake", "spec", "plan"]);
    assert_eq!(resumed["sessions"].as_array().unwrap().len(), 1);
    assert_eq!(resumed["sessions"][0]["attempt"], 0);
    assert_eq!(resumed["visits"][1]["gates"][0]["answer"], "approved");
    assert_eq!(resumed["openGates"], json!([]));
    assert_eq!(resumed["packet"]["argv"], json!(["new-claude"]));
    assert!(
        resumed["packet"]["materials"]["gateAnswers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|gate| gate["answer"] == "approved")
    );
    let session = f.expect("stage", "plan").await;
    f.submit(&session, json!({ "outputs": "Plan after rerun" })).await;
    let gated = f.run(resumed["id"].as_str().unwrap()).await;
    assert_eq!(gated["status"], "gated");
    assert_eq!(gated["openGates"][0]["name"], "approve-plan");

    let (status, restarted) = post_as(&f.app, TOKEN, &route, json!({ "mode": "all" })).await;
    assert_eq!(status, 201, "{restarted:#}");
    assert_ne!(restarted["id"], resumed["id"]);
    assert_eq!(stages(&restarted), ["intake"]);
    assert_eq!(restarted["intent"], failed["intent"]);
    assert_eq!(restarted["repositories"], failed["repositories"]);
    let unchanged = f.run(&original).await;
    assert_eq!(unchanged["status"], "failed");
    assert_eq!(unchanged["sessions"], failed["sessions"]);
}

#[tokio::test]
async fn a_next_that_is_not_an_edge_fails_the_attempt() {
    let f = Forge::new().await;
    let run = f.create("Add --dry-run").await;
    let id = run["id"].as_str().unwrap();
    let s = f.expect("stage", "intake").await;
    let a = f.submit(&s, json!({ "outputs": "x", "next": "deploy" })).await;
    assert_eq!(a["outcome"], "retry");
    assert!(a["detail"].as_str().unwrap().contains("not an outgoing edge"), "{a:#}");
    let run = f.run(id).await;
    assert_eq!(run["status"], "running");
    assert_eq!(stages(&run), ["intake"], "the run did not move");
    assert_eq!(run["visits"][0]["attempts"], 1);
    assert!(run["visits"][0].get("outputs").is_none());

    // The same session comes back as attempt 2; after maxAttemptsPerVisit failures the run fails.
    let s = f.expect("stage", "intake").await;
    assert_eq!(s["attempt"], 2);
    assert_eq!(
        f.submit(&s, json!({ "outputs": "x" })).await["outcome"],
        "retry",
        "next is required with two edges"
    );
    let s = f.expect("stage", "intake").await;
    let a = f.submit(&s, json!({ "outputs": "x", "next": "plan" })).await;
    assert_eq!(a["outcome"], "failed");
    assert_eq!(a["runStatus"], "failed");
    assert!(
        f.run(id).await["reason"]
            .as_str()
            .unwrap()
            .contains("maxAttemptsPerVisit")
    );
}

#[tokio::test]
async fn end_is_a_next_only_through_a_declared_edge() {
    let f = Forge::new().await;
    let run = f.create("Add --dry-run").await;
    let id = run["id"].as_str().unwrap();
    // intake declares an edge to end, so its contract offers it.
    let s = f.expect("stage", "intake").await;
    let contract = s["packet"]["instructions"]["result"].as_str().unwrap();
    assert!(contract.contains("`end` finishes this scope"), "{contract}");
    f.submit(&s, json!({ "outputs": "x", "next": "spec" })).await;
    f.step("stage", "spec", json!({ "outputs": "SPEC" })).await;
    f.answer(id, "freeze", "approved").await;
    // spec routes back to spec or on to plan: a worker cannot finish the run from it.
    let s = f.expect("routing", "spec").await;
    let contract = s["packet"]["instructions"]["result"].as_str().unwrap();
    assert!(!contract.contains("`end`"), "{contract}");
    let a = f.submit(&s, json!({ "next": "end" })).await;
    assert_eq!(a["outcome"], "retry", "{a:#}");
    assert!(a["detail"].as_str().unwrap().contains("not an outgoing edge"), "{a:#}");
    let run = f.run(id).await;
    assert_eq!(run["status"], "running");
    assert_eq!(stages(&run), ["intake", "spec"], "the run did not end");
}

#[tokio::test]
async fn a_looping_audit_hits_max_stage_visits() {
    let f = Forge::new().await;
    let id = f.to_plan("Add --dry-run").await;
    f.step("stage", "plan", json!({ "outputs": "plan" })).await;
    // intake, spec, plan: 3 visits so far. implement + audit pairs until the budget runs out.
    let mut loops = 0;
    loop {
        let (_, a) = f.step("stage", "implement", json!({ "outputs": "diff" })).await;
        if a["runStatus"] == "failed" {
            break;
        }
        f.step("stage", "audit", json!({ "outputs": "FAIL: no test" })).await;
        let (_, a) = f.step("routing", "audit", json!({ "next": "implement" })).await;
        loops += 1;
        if a["runStatus"] == "failed" {
            break;
        }
        assert!(loops < 30, "the budget never stopped the loop");
    }
    let run = f.run(&id).await;
    assert_eq!(run["status"], "failed");
    assert!(
        run["reason"].as_str().unwrap().contains("maxStageVisits (25)"),
        "{}",
        run["reason"]
    );
    assert_eq!(run["stageVisits"], 25);
    assert_eq!(run["budget"]["stageVisits"], 25);
    assert!(f.claim().await.is_none());
}

#[tokio::test]
async fn a_stale_lease_gets_409_and_nothing_is_stored() {
    let f = Forge::new().await;
    let run = f.create("Add --dry-run").await;
    let id = run["id"].as_str().unwrap();
    let first = f.expect("stage", "intake").await;
    // The lease runs out without a heartbeat; the attempt fails and the session is ready again.
    f.state.advance_clock(61_000);
    let second = f.expect("stage", "intake").await;
    assert_eq!(second["sessionId"], first["sessionId"]);
    assert_ne!(second["leaseId"], first["leaseId"]);
    assert_eq!(second["attempt"], 2);

    let (status, body) = f
        .submit_raw(
            &first,
            first["leaseId"].as_str().unwrap(),
            0,
            json!({ "outputs": "STALE", "next": "spec" }),
        )
        .await;
    assert_eq!(status, 409, "{body:#}");
    assert_matches_schema("Problem", &body);
    let sid = first["sessionId"].as_str().unwrap();
    let (status, _) = post_as(
        &f.app,
        RUNNER_TOKEN,
        &format!("/sessions/{sid}/heartbeat"),
        json!({ "leaseId": first["leaseId"] }),
    )
    .await;
    assert_eq!(status, 409);
    let (status, _) = post_as(
        &f.app,
        RUNNER_TOKEN,
        &format!("/sessions/{sid}/log"),
        json!({ "leaseId": first["leaseId"], "seq": 0, "chunk": "STALE" }),
    )
    .await;
    assert_eq!(status, 409);
    let run = f.run(id).await;
    assert_eq!(stages(&run), ["intake"]);
    assert!(!run.to_string().contains("STALE"));

    // The live lease still works, and a heartbeat extends it.
    let (status, lease) = post_as(
        &f.app,
        RUNNER_TOKEN,
        &format!("/sessions/{sid}/heartbeat"),
        json!({ "leaseId": second["leaseId"] }),
    )
    .await;
    assert_eq!(status, 200);
    assert_matches_schema("Lease", &lease);
    f.state.advance_clock(40_000);
    f.state.tick().unwrap();
    let (status, _) = post_as(
        &f.app,
        RUNNER_TOKEN,
        &format!("/sessions/{sid}/heartbeat"),
        json!({ "leaseId": second["leaseId"] }),
    )
    .await;
    assert_eq!(status, 200);
    f.submit(&second, json!({ "outputs": "ok", "next": "spec" })).await;
    assert_eq!(stages(&f.run(id).await), ["intake", "spec"]);
}

#[tokio::test]
async fn cancel_revokes_the_lease() {
    let f = Forge::new().await;
    let run = f.create("Add --dry-run").await;
    let id = run["id"].as_str().unwrap();
    let s = f.expect("stage", "intake").await;
    let (status, run) = post_as(
        &f.app,
        TOKEN,
        &format!("/factories/default/runs/{id}/cancel"),
        json!({}),
    )
    .await;
    assert_eq!(status, 200, "{run:#}");
    assert_eq!(run["status"], "cancelled");
    assert_eq!(run["sessions"][0]["status"], "cancelled");
    assert!(run["finishedAt"].is_string());
    let sid = s["sessionId"].as_str().unwrap();
    let (status, _) = post_as(
        &f.app,
        RUNNER_TOKEN,
        &format!("/sessions/{sid}/heartbeat"),
        json!({ "leaseId": s["leaseId"] }),
    )
    .await;
    assert_eq!(status, 409);
    let (status, _) = f
        .submit_raw(
            &s,
            s["leaseId"].as_str().unwrap(),
            0,
            json!({ "outputs": "x", "next": "spec" }),
        )
        .await;
    assert_eq!(status, 409);
    assert_eq!(
        post_as(
            &f.app,
            TOKEN,
            &format!("/factories/default/runs/{id}/cancel"),
            json!({})
        )
        .await
        .0,
        409
    );
    assert!(f.claim().await.is_none());
}

#[tokio::test]
async fn log_chunks_are_stored_with_secrets_redacted() {
    let f = Forge::new().await;
    f.create("Add --dry-run").await;
    let s = f.expect("stage", "intake").await;
    let sid = s["sessionId"].as_str().unwrap();
    let uri = format!("/sessions/{sid}/log");
    let log = |seq: i64, chunk: String| {
        post_as(
            &f.app,
            RUNNER_TOKEN,
            &uri,
            json!({ "leaseId": s["leaseId"], "seq": seq, "chunk": chunk }),
        )
    };
    let (status, a) = log(0, format!("export KEY={ANTHROPIC}\npush with {GITHUB}\n")).await;
    assert_eq!(status, 200);
    assert_matches_schema("LogAppended", &a);
    assert_eq!(a, json!({ "seq": 1, "duplicate": false }));
    // A repeated runner seq is acknowledged once.
    assert_eq!(log(0, "again".into()).await.1, json!({ "seq": 1, "duplicate": true }));
    assert_eq!(log(1, "done".into()).await.1["seq"], 2);

    let (resp, body) = send_json(
        &f.app,
        authed("GET", &format!("/sessions/{sid}/log"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(resp.status(), 200);
    assert_matches_schema("SessionLog", &body);
    let text = body["chunks"][0]["text"].as_str().unwrap();
    assert_eq!(
        text,
        "export KEY=[secret:ANTHROPIC_API_KEY]\npush with [secret:GITHUB_TOKEN]\n"
    );
    assert_eq!(body["last"], 2);
    let (_, body) = send_json(
        &f.app,
        authed("GET", &format!("/sessions/{sid}/log?after=1"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(body["chunks"].as_array().unwrap().len(), 1);

    // A secret in result.json is redacted before it is stored.
    f.submit(&s, json!({ "outputs": format!("used {GITHUB}"), "next": "spec" }))
        .await;
    let run = f.run(s["runId"].as_str().unwrap()).await;
    assert_eq!(run["visits"][0]["outputs"], "used [secret:GITHUB_TOKEN]");
}

#[tokio::test]
async fn runs_are_read_back_from_sqlite() {
    let dir = tempfile::tempdir().unwrap();
    copy_tree(&example(), dir.path());
    let db_path = dir.path().join("forge.sqlite");
    let config = server::Config::build(None, None, None, Some(dir.path().to_str().unwrap()), None, None).unwrap();
    let ids: Vec<String> = {
        let db = Db::open(&db_path).unwrap();
        server::bootstrap_default(&db, dir.path()).unwrap();
        db.add_operator_token(&forge_core::tokens::hash(TOKEN), "FORGE_TOKEN")
            .unwrap();
        db.put_executor("claude-code", &["claude".to_string()], "test").unwrap();
        let app = server::app(AppState::new(config.clone(), db).unwrap());
        let mut ids = Vec::new();
        for intent in ["first", "second"] {
            let (status, run) = post_as(&app, TOKEN, "/factories/default/runs", json!({ "intent": intent })).await;
            assert_eq!(status, 201);
            ids.push(run["id"].as_str().unwrap().to_string());
        }
        ids
    };
    // A new server over the same file sees both runs, newest first.
    let app = server::app(AppState::new(config, Db::open(&db_path).unwrap()).unwrap());
    let (resp, list) = send_json(
        &app,
        authed("GET", "/factories/default/runs").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(resp.status(), 200);
    assert_matches_schema("RunList", &list);
    let got: Vec<&str> = list["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert_eq!(got, [ids[1].as_str(), ids[0].as_str()]);
    assert_eq!(list["runs"][0]["intent"], "second");
    assert_eq!(list["runs"][0]["stage"], "intake");
    let (resp, run) = send_json(
        &app,
        authed("GET", &format!("/factories/default/runs/{}", ids[0]))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(resp.status(), 200);
    assert_eq!(run["intent"], "first");
    let (resp, _) = send_json(
        &app,
        authed("GET", "/factories/default/runs/run_nope")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(resp.status(), 404);
}

#[tokio::test]
async fn create_run_refuses_what_it_cannot_run() {
    // No executor row for the harness type.
    let dir = tempfile::tempdir().unwrap();
    copy_tree(&example(), dir.path());
    let app = server::app(state(dir.path()));
    let (status, body) = post_as(&app, TOKEN, "/factories/default/runs", json!({ "intent": "x" })).await;
    assert_eq!(status, 422, "{body:#}");
    assert!(
        body["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["rule"] == "executor-missing")
    );
    assert_matches_schema("Problem", &body);

    // Repositories have to be listed even when a request uses a full URL.
    let f = Forge::new().await;
    let (status, body) = post_as(
        &f.app,
        TOKEN,
        "/factories/default/runs",
        json!({ "intent": "x", "repositories": [{ "url": "https://github.com/acme/unlisted" }] }),
    )
    .await;
    assert_eq!(status, 422, "{body}");
    assert!(body.to_string().contains("not in factory.yaml repositories"));
    let f = Forge::new().await;
    let (status, body) = post_as(
        &f.app,
        TOKEN,
        "/factories/default/runs",
        json!({ "intent": "x", "repositories": [{ "owner": "acme", "name": "gadgets" }] }),
    )
    .await;
    assert_eq!(status, 422);
    assert!(body.to_string().contains("acme/gadgets"));
    let (status, _) = post_as(
        &f.app,
        TOKEN,
        "/factories/default/runs",
        json!({ "intent": "x", "extra": 1 }),
    )
    .await;
    assert_eq!(status, 400);
    // A deferred repository named by the request is prepared.
    let (status, run) = post_as(
        &f.app,
        TOKEN,
        "/factories/default/runs",
        json!({ "intent": "docs too", "repositories": [{ "owner": "acme", "name": "widgets-docs" }] }),
    )
    .await;
    assert_eq!(status, 201);
    assert_eq!(run["repositories"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn runner_tokens_and_operator_tokens_stay_apart() {
    let f = Forge::new().await;
    // An operator token cannot claim, and a runner token cannot create runs or answer gates.
    let (status, _) = post_as(&f.app, TOKEN, "/sessions/claim", json!({ "machineId": f.machine })).await;
    assert_eq!(status, 401);
    let (status, _) = post_as(
        &f.app,
        RUNNER_TOKEN,
        "/factories/default/runs",
        json!({ "intent": "x" }),
    )
    .await;
    assert_eq!(status, 401);
    // A runner token cannot register a name it is not bound to.
    let (status, _) = post_as(
        &f.app,
        RUNNER_TOKEN,
        "/runners/register",
        json!({ "machine": "m", "names": ["gpu"], "provider": "host" }),
    )
    .await;
    assert_eq!(status, 403);
    // Registering again keeps the id.
    let (_, again) = post_as(
        &f.app,
        RUNNER_TOKEN,
        "/runners/register",
        json!({ "machine": "test-box", "names": ["host"], "provider": "host" }),
    )
    .await;
    assert_eq!(again["machineId"], f.machine.as_str());
    let (status, _) = post_as(
        &f.app,
        RUNNER_TOKEN,
        "/sessions/claim",
        json!({ "machineId": "mach_nope" }),
    )
    .await;
    assert_eq!(status, 404);

    f.create("x").await;
    let s = f.expect("stage", "intake").await;
    let (resp, list) = send_json(&f.app, authed("GET", "/runners").body(Body::empty()).unwrap()).await;
    assert_eq!(resp.status(), 200);
    assert_matches_schema("RunnerList", &list);
    assert_eq!(list["machines"][0]["leases"][0]["sessionId"], s["sessionId"]);
    assert_eq!(list["endpoints"][0]["name"], "host");
    assert_eq!(list["endpoints"][0]["tokenEnv"], "FORGE_RUNNER_TOKEN");
}

#[tokio::test]
async fn a_run_reaches_done_and_records_the_pull_request() {
    let f = Forge::new().await;
    let id = f.to_plan("Add --dry-run").await;
    f.step("stage", "plan", json!({ "outputs": "plan" })).await;
    f.step("stage", "implement", json!({ "outputs": "diff" })).await;
    f.step("stage", "audit", json!({ "outputs": "PASS" })).await;
    f.step("routing", "audit", json!({ "next": "handoff" })).await;
    let (_, a) = f
        .step(
            "stage",
            "handoff",
            json!({ "outputs": "Opened the PR.", "pullRequest": "https://github.com/acme/widgets/pull/7" }),
        )
        .await;
    assert_eq!(a["runStatus"], "done");
    let run = f.run(&id).await;
    assert_eq!(run["status"], "done");
    assert_eq!(run["pullRequest"], "https://github.com/acme/widgets/pull/7");
    assert_eq!(
        stages(&run),
        ["intake", "spec", "plan", "implement", "audit", "handoff"]
    );
    assert!(run.get("packet").is_none());
    assert!(f.claim().await.is_none());
}

#[tokio::test]
async fn max_wall_clock_minutes_fails_the_run() {
    let f = Forge::new().await;
    let run = f.create("Add --dry-run").await;
    let id = run["id"].as_str().unwrap();
    f.state.advance_clock(241 * 60_000);
    f.state.tick().unwrap();
    let run = f.run(id).await;
    assert_eq!(run["status"], "failed");
    assert!(run["reason"].as_str().unwrap().contains("maxWallClockMinutes (240)"));
    assert!(f.claim().await.is_none());
}

#[tokio::test]
async fn time_waiting_at_a_gate_does_not_count_against_the_wall_clock() {
    let f = Forge::new().await;
    let run = f.create("Add --dry-run").await;
    let id = run["id"].as_str().unwrap();
    f.step(
        "stage",
        "intake",
        json!({ "outputs": "Add --dry-run.", "next": "spec" }),
    )
    .await;
    let (_, a) = f.step("stage", "spec", json!({ "outputs": "SPEC v1" })).await;
    assert_eq!(a["runStatus"], "gated");

    // Overnight at the gate: past the 240-minute budget, and the run still waits.
    f.state.advance_clock(600 * 60_000);
    f.state.tick().unwrap();
    assert_eq!(f.run(id).await["status"], "gated");

    assert_eq!(f.answer(id, "freeze", "approved").await.0, 200);
    f.state.advance_clock(200 * 60_000);
    f.state.tick().unwrap();
    assert_eq!(f.run(id).await["status"], "running", "200 minutes of work so far");

    f.state.advance_clock(50 * 60_000);
    f.state.tick().unwrap();
    let run = f.run(id).await;
    assert_eq!(run["status"], "failed");
    assert!(run["reason"].as_str().unwrap().contains("maxWallClockMinutes (240)"));
}

#[tokio::test]
async fn a_runner_token_on_an_operator_route_names_the_token_it_needs() {
    let f = Forge::new().await;
    for uri in ["/factories/default/runs", "/runners"] {
        let req = request("GET", uri)
            .header("authorization", format!("Bearer {RUNNER_TOKEN}"))
            .body(Body::empty())
            .unwrap();
        let (resp, body) = send_json(&f.app, req).await;
        assert_eq!(resp.status(), 401, "{uri}");
        assert!(
            body["detail"]
                .as_str()
                .unwrap()
                .contains("operator token (forge_op_...)"),
            "{uri}: {body}"
        );
    }
}
