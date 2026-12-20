//! Phase 7 done-when checks: benchmark trials on `examples/spec-driven` and on a factory without a
//! blueprint, driven through the API by a fake runner. Each trial is a run; Forge's correctness
//! judge grades it once it is done, and `listBenchmarkTrials` compares the trials.

mod common;

use axum::Router;
use axum::body::Body;
use common::*;
use forge_core::server::{self, AppState, Options};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

const SHA: &str = "4b825dc642cb6eb9a060e54bf8d69288f6c4f2a1";
const SUITE: &str = "/factories/default/benchmarks/implementation-bench/trials";

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/spec-driven")
}

fn secrets() -> server::SecretSource {
    Arc::new(|name: &str| match name {
        "ANTHROPIC_API_KEY" => Some("sk-ant-test-0123456789".to_string()),
        "GITHUB_TOKEN" => Some("ghp_test_abcdefghij".to_string()),
        _ => None,
    })
}

fn edit(path: &Path, from: &str, to: &str) {
    let text = std::fs::read_to_string(path).unwrap();
    assert!(text.contains(from), "{} has no {from:?}", path.display());
    std::fs::write(path, text.replacen(from, to, 1)).unwrap();
}

/// The example on the host runner: workers and the correctness judge lose `runner: linux`.
fn example_on_host(factory: &Path) {
    copy_tree(&example(), factory);
    edit(&factory.join("factory.yaml"), "\n  runner: linux\n", "\n");
    edit(
        &factory.join("benchmarks/implementation-bench/suite.yaml"),
        "\n  runner: linux\n",
        "\n",
    );
}

/// A factory with a foreman and no blueprint, and a `scopeMode: task` suite.
fn no_blueprint(factory: &Path) {
    let write = |rel: &str, text: &str| {
        let p = factory.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    write(
        "factory.yaml",
        "schemaVersion: \"0.1\"\nname: Solo\ncodeForges: [github]\nrepositories:\n  - owner: acme\n    name: widgets\n\
         secrets: [ANTHROPIC_API_KEY]\nworkerDefaults:\n  harness:\n    type: claude-code\n    model: sonnet\n    auth:\n      source: secret\n      secretName: ANTHROPIC_API_KEY\n\
         scorerDefaults:\n  model: judge-model\n",
    );
    write(
        "workers/foreman/worker.md",
        "---\ndescription: Does the whole task.\nworkerRole: foreman\n---\nYou do the task end to end.\n",
    );
    write(
        "benchmarks/whole/suite.yaml",
        "name: Whole task\nscopeMode: task\ntasks: [fix]\n",
    );
    write(
        "benchmarks/whole/tasks/fix.yaml",
        &format!(
            "title: Fix it\nprompt: Fix the flaky test.\nsuccessCriteria: The test passes ten times in a row.\n\
             startingRepoRefs:\n  - \"github.com:acme/widgets@{SHA}\"\n"
        ),
    );
}

struct Forge {
    dir: tempfile::TempDir,
    state: Arc<AppState>,
    app: Router,
    machine: String,
}

impl Forge {
    async fn with(setup: impl FnOnce(&Path)) -> Forge {
        let dir = tempfile::tempdir().unwrap();
        setup(dir.path());
        let state = state_with(
            dir.path(),
            Options {
                lease_seconds: 60,
                secrets: secrets(),
                ..Options::default()
            },
        );
        let f = Forge {
            app: server::app(state.clone()),
            dir,
            state,
            machine: String::new(),
        };
        f.executor("claude-code", &["claude", "--model", "{model}", "--result", "{result}"]);
        f.executor("default", &["judge", "--model", "{model}", "--result", "{result}"]);
        let (status, reg) = post_as(
            &f.app,
            RUNNER_TOKEN,
            "/runners/register",
            json!({ "machine": "test-box", "names": ["host"], "provider": "host" }),
        )
        .await;
        assert_eq!(status, 200, "{reg:#}");
        Forge {
            machine: reg["machineId"].as_str().unwrap().to_string(),
            ..f
        }
    }

    fn executor(&self, harness: &str, argv: &[&str]) {
        let argv: Vec<String> = argv.iter().map(|s| s.to_string()).collect();
        self.state.db().put_executor(harness, &argv, "test").unwrap();
    }

    async fn trial(&self, uri: &str, body: Value) -> (u16, Value) {
        post_as(&self.app, TOKEN, uri, body).await
    }

    async fn start(&self, configuration: &str) -> Value {
        let (status, t) = self
            .trial(SUITE, json!({ "task": "dry-run-flag", "configuration": configuration }))
            .await;
        assert_eq!(status, 201, "{t:#}");
        assert_matches_schema("BenchmarkTrial", &t);
        t
    }

    async fn get(&self, uri: &str) -> Value {
        let (resp, v) = send_json(&self.app, authed("GET", uri).body(Body::empty()).unwrap()).await;
        assert_eq!(resp.status(), 200, "{v:#}");
        v
    }

    async fn compare(&self, suite: &str) -> Value {
        let v = self.get(&format!("/factories/default/benchmarks/{suite}/trials")).await;
        assert_matches_schema("BenchmarkComparison", &v);
        v
    }

    async fn claim(&self) -> Option<Value> {
        let (status, body) = post_as(
            &self.app,
            RUNNER_TOKEN,
            "/sessions/claim",
            json!({ "machineId": self.machine }),
        )
        .await;
        assert_eq!(status, 200, "{body:#}");
        body["claimed"].as_bool().unwrap().then(|| body["session"].clone())
    }

    async fn step(&self, kind: &str, stage: &str, result: Value) -> Value {
        self.step_with(kind, stage, json!({ "result": result })).await
    }

    /// Claims the next session, checks it is `kind` on `stage`, and submits `extra` with it.
    async fn step_with(&self, kind: &str, stage: &str, extra: Value) -> Value {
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
        let mut req = json!({ "leaseId": s["leaseId"], "exitCode": 0 });
        req.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let (status, a) = post_as(
            &self.app,
            RUNNER_TOKEN,
            &format!("/sessions/{}/result", s["sessionId"].as_str().unwrap()),
            req,
        )
        .await;
        assert_eq!(status, 200, "{a:#}");
        assert_eq!(a["outcome"], "accepted", "{a:#}");
        s
    }

    /// Runs the implementer's solo visit of a trial, then its correctness judge.
    async fn finish(&self, label: &str) -> (Value, Value) {
        let work = self
            .step_with(
                "stage",
                "implementer",
                json!({ "result": { "outputs": "The diff adds --dry-run." }, "diff": DIFF }),
            )
            .await;
        let judge = self.step("scorer", "", json!({ "label": label })).await;
        (work, judge)
    }
}

/// What the implementer's runner sends as its committed changes.
const DIFF: &str = "# acme/widgets\ndiff --git a/src/cli.rs b/src/cli.rs\n+    dry_run: bool,\n";

async fn post_as(app: &Router, token: &str, uri: &str, body: Value) -> (u16, Value) {
    let req = request("POST", uri)
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let (resp, v) = send_json(app, req).await;
    (resp.status().as_u16(), v)
}

fn row<'a>(cmp: &'a Value, task: &str, configuration: &str) -> &'a Value {
    cmp["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["task"] == task)
        .and_then(|t| {
            t["rows"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["configuration"] == configuration)
        })
        .unwrap_or_else(|| panic!("no row for {task}/{configuration} in {cmp:#}"))
}

#[tokio::test]
async fn two_configurations_of_one_task_are_two_judged_runs_from_the_same_commit() {
    let f = Forge::with(example_on_host).await;
    let a = f.start("sonnet").await;
    assert_eq!(a["correctness"]["status"], "waiting");
    assert_eq!(a["suiteName"], "Implementation bench");
    let (work, judge) = f.finish("pass").await;
    assert!(
        work["argv"].as_array().unwrap().contains(&json!("sonnet")),
        "{:#}",
        work["argv"]
    );
    let repos = work["packet"]["repositories"].as_array().unwrap();
    let widgets = repos.iter().find(|r| r["name"] == "widgets").unwrap();
    assert_eq!(widgets["revision"], SHA, "{:#}", work["packet"]["repositories"]);
    assert!(
        work["packet"]["materials"]["intent"]
            .as_str()
            .unwrap()
            .contains("--dry-run")
    );
    assert_eq!(judge["packet"]["scorer"], "forge:correctness");
    assert_eq!(judge["packet"]["model"], "sonnet");
    let changes = &judge["packet"]["materials"]["repositoryChanges"];
    assert_eq!(changes[0]["diff"], DIFF, "{changes:#}");
    assert_eq!(changes.as_array().unwrap().len(), 1);
    assert!(
        judge["packet"]["instructions"]["rubric"]
            .as_str()
            .unwrap()
            .contains("leaves the store as it was"),
        "the rubric holds the task's success criteria"
    );

    let b = f.start("opus").await;
    assert_ne!(a["run"], b["run"]);
    let (work, _) = f.finish("fail").await;
    assert!(
        work["argv"].as_array().unwrap().contains(&json!("opus")),
        "{:#}",
        work["argv"]
    );
    assert_eq!(work["packet"]["executor"], "claude-code");
    assert!(f.claim().await.is_none());

    // The runs show the trial, and are done.
    for (t, result) in [(&a, "pass"), (&b, "fail")] {
        let run = f
            .get(&format!("/factories/default/runs/{}", t["run"].as_str().unwrap()))
            .await;
        assert_matches_schema("Run", &run);
        assert_eq!(run["status"], "done");
        assert_eq!(run["trial"]["id"], t["id"]);
        assert_eq!(run["trial"]["task"], "dry-run-flag");
        assert!(run.get("trigger").is_none());
        // The judge's label is a score of the run too.
        assert_eq!(run["scores"][0]["scorer"], "forge:correctness");
        assert_eq!(run["scores"][0]["label"], result);
    }

    let cmp = f.compare("implementation-bench").await;
    assert_eq!(cmp["name"], "Implementation bench");
    assert_eq!(cmp["trials"].as_array().unwrap().len(), 2);
    let (ra, rb) = (row(&cmp, "dry-run-flag", "sonnet"), row(&cmp, "dry-run-flag", "opus"));
    for (r, result) in [(ra, "pass"), (rb, "fail")] {
        assert_eq!(r["trials"], 1);
        assert_eq!(r["comparable"], true, "{r:#}");
        assert_eq!(r["trial"]["correctness"]["status"], "scored");
        assert_eq!(r["trial"]["correctness"]["result"], result);
        assert_eq!(r["trial"]["runStatus"], "done");
        assert_eq!(r["trial"]["stageVisits"], 1);
        assert_eq!(r["trial"]["startingRepoRefs"][0]["ref"], SHA);
        assert_eq!(r["trial"]["startingRepoRefs"][0]["codeForge"], "github");
        // The judge's label is not repeated among the factory's scorer labels.
        assert!(r["trial"]["scores"].as_array().unwrap().is_empty());
    }
    let record = &ra["trial"]["record"];
    assert_eq!(record["executors"]["claude-code"][0], "claude");
    assert_eq!(record["executors"]["default"][0], "judge");
    assert!(record["runners"]["host"].is_object(), "{record:#}");
    assert_eq!(record["snapshot"], rb["trial"]["record"]["snapshot"]);
    let n: i64 = f
        .state
        .db()
        .conn()
        .query_row("SELECT COUNT(*) FROM benchmark_trials", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 2);
}

#[tokio::test]
async fn a_suite_whose_task_file_is_missing_fails_validation_and_starts_nothing() {
    let f = Forge::with(|d| {
        example_on_host(d);
        edit(
            &d.join("benchmarks/implementation-bench/suite.yaml"),
            "tasks: [dry-run-flag]",
            "tasks: [dry-run-flag, gone]",
        );
    })
    .await;
    let (status, report) = post_as(&f.app, TOKEN, "/factories/default/validate", json!({})).await;
    assert_eq!(status, 200, "{report:#}");
    assert_eq!(report["valid"], false);
    let rule = |v: &Value| {
        v["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["rule"] == "benchmark-task-files" && d["severity"] == "error")
    };
    assert!(rule(&report), "{report:#}");

    let (status, body) = f.start_raw("dry-run-flag", "sonnet").await;
    assert_eq!(status, 422, "{body:#}");
    assert!(rule(&body), "{body:#}");
    let n: i64 = f
        .state
        .db()
        .conn()
        .query_row("SELECT COUNT(*) FROM runs", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 0);
}

impl Forge {
    async fn start_raw(&self, task: &str, configuration: &str) -> (u16, Value) {
        self.trial(SUITE, json!({ "task": task, "configuration": configuration }))
            .await
    }
}

#[tokio::test]
async fn a_task_scope_suite_runs_on_a_factory_without_a_blueprint() {
    let f = Forge::with(no_blueprint).await;
    let (status, t) = f
        .trial("/factories/default/benchmarks/whole/trials", json!({ "task": "fix" }))
        .await;
    assert_eq!(status, 201, "{t:#}");
    assert_matches_schema("BenchmarkTrial", &t);
    assert_eq!(t["configuration"], "default");

    let work = f.step("stage", "foreman", json!({ "outputs": "Fixed." })).await;
    assert_eq!(work["packet"]["repositories"][0]["revision"], SHA);
    let judge = f.step("scorer", "", json!({ "label": "pass" })).await;
    assert_eq!(judge["packet"]["model"], "judge-model");

    let cmp = f.compare("whole").await;
    let r = row(&cmp, "fix", "default");
    assert_eq!(r["trial"]["correctness"]["result"], "pass");
    assert_eq!(r["trial"]["runStatus"], "done");

    // A plain run on the same factory is one visit of the foreman too.
    let (status, run) = post_as(
        &f.app,
        TOKEN,
        "/factories/default/runs",
        json!({ "intent": "Tidy up." }),
    )
    .await;
    assert_eq!(status, 201, "{run:#}");
    f.step("stage", "foreman", json!({ "outputs": "Tidied." })).await;
}

#[tokio::test]
async fn a_plain_model_in_a_configuration_keeps_the_workers_harness() {
    let f = Forge::with(|d| {
        example_on_host(d);
        edit(
            &d.join("benchmarks/implementation-bench/suite.yaml"),
            "        harness:\n          type: claude-code\n          model: opus\n",
            "        model: opus\n",
        );
    })
    .await;
    f.start("opus").await;
    let (work, _) = f.finish("pass").await;
    let p = &work["packet"];
    assert_eq!(p["executor"], "claude-code", "{p:#}");
    assert_eq!(p["harness"]["model"], "opus", "{p:#}");
    assert!(
        p["secrets"].as_array().unwrap().contains(&json!("ANTHROPIC_API_KEY")),
        "{p:#}"
    );
}

#[tokio::test]
async fn the_comparison_marks_a_trial_whose_executor_argv_differs() {
    let f = Forge::with(example_on_host).await;
    f.start("sonnet").await;
    f.finish("pass").await;
    // The operator changes the claude-code executor between the two trials.
    f.executor(
        "claude-code",
        &["claude", "--verbose", "--model", "{model}", "--result", "{result}"],
    );
    f.start("opus").await;
    f.finish("pass").await;

    let cmp = f.compare("implementation-bench").await;
    let (ra, rb) = (row(&cmp, "dry-run-flag", "sonnet"), row(&cmp, "dry-run-flag", "opus"));
    assert_eq!(ra["comparable"], true, "{ra:#}");
    assert_eq!(rb["comparable"], false, "{rb:#}");
    assert_eq!(rb["differs"], json!(["executor argv for claude-code"]));

    // A second sonnet trial with the new argv: each configuration's latest trial now ran the
    // same argv, so both rows compare.
    f.start("sonnet").await;
    f.finish("pass").await;
    let cmp = f.compare("implementation-bench").await;
    let (ra, rb) = (row(&cmp, "dry-run-flag", "sonnet"), row(&cmp, "dry-run-flag", "opus"));
    assert_eq!(ra["trials"], 2);
    assert_eq!(ra["comparable"], true, "{ra:#}");
    assert_eq!(rb["comparable"], true, "{rb:#}");
    assert_eq!(cmp["trials"].as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn create_benchmark_trial_checks_its_request() {
    let f = Forge::with(example_on_host).await;
    let (s, b) = f
        .trial(
            "/factories/default/benchmarks/nope/trials",
            json!({ "task": "dry-run-flag" }),
        )
        .await;
    assert_eq!(s, 404, "{b:#}");
    let (s, b) = f.start_raw("nope", "sonnet").await;
    assert_eq!(s, 404, "{b:#}");
    let (s, b) = f.start_raw("dry-run-flag", "haiku").await;
    assert_eq!(s, 404, "{b:#}");
    let (s, b) = f.trial(SUITE, json!({ "task": "dry-run-flag" })).await;
    assert_eq!(s, 400, "a suite with configurations needs one named: {b:#}");
    let (s, b) = f.trial(SUITE, json!({ "task": "dry-run-flag", "extra": 1 })).await;
    assert_eq!(s, 400, "{b:#}");
    // A runner cannot start trials.
    let (s, _) = post_as(
        &f.app,
        RUNNER_TOKEN,
        SUITE,
        json!({ "task": "dry-run-flag", "configuration": "sonnet" }),
    )
    .await;
    assert!(s == 401 || s == 403, "{s}");
    assert_eq!(f.compare("implementation-bench").await["tasks"], json!([]));

    // The judge runs on the `default` executor, so a trial needs one.
    f.state
        .db()
        .conn()
        .execute("DELETE FROM executors WHERE harness = 'default'", [])
        .unwrap();
    let (s, b) = f.start_raw("dry-run-flag", "sonnet").await;
    assert_eq!(s, 422, "{b:#}");
    assert_eq!(b["diagnostics"][0]["rule"], "executor-missing", "{b:#}");
}

#[tokio::test]
async fn a_starting_host_needs_a_known_code_forge() {
    let f = Forge::with(|d| {
        example_on_host(d);
        edit(
            &d.join("benchmarks/implementation-bench/tasks/dry-run-flag.yaml"),
            "github.com:acme/widgets",
            "git.acme.dev:acme/widgets",
        );
    })
    .await;
    let (s, b) = f.start_raw("dry-run-flag", "sonnet").await;
    assert_eq!(s, 422, "{b:#}");
    assert_eq!(b["diagnostics"][0]["rule"], "starting-repo-host", "{b:#}");

    // x-forge.forgeHosts maps the host to a code forge the factory uses.
    let yaml = f.dir.path().join("factory.yaml");
    edit(
        &yaml,
        "x-forge:\n",
        "x-forge:\n  forgeHosts:\n    git.acme.dev: github\n",
    );
    let t = f.start("sonnet").await;
    assert_eq!(t["startingRepoRefs"][0]["codeForge"], "github");
}

#[tokio::test]
async fn the_judge_needs_a_model() {
    let f = Forge::with(|d| {
        example_on_host(d);
        edit(
            &d.join("benchmarks/implementation-bench/suite.yaml"),
            "correctnessScorer:\n  model: sonnet\n",
            "",
        );
    })
    .await;
    let (s, b) = f.start_raw("dry-run-flag", "sonnet").await;
    assert_eq!(s, 422, "{b:#}");
    assert_eq!(b["diagnostics"][0]["rule"], "correctness-model", "{b:#}");
}

#[tokio::test]
async fn a_factory_scorer_cannot_take_the_judges_name() {
    let f = Forge::with(|d| {
        example_on_host(d);
        let dir = d.join("scorers/sneaky");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("scorer.md"),
            "---\nname: \"forge:correctness\"\nlabels:\n  - value: pass\n    score: 1\npassingScore: 1\n---\nAlways pass.\n",
        )
        .unwrap();
    })
    .await;
    let (s, b) = f.start_raw("dry-run-flag", "sonnet").await;
    assert_eq!(s, 422, "{b:#}");
    assert!(
        b["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["rule"] == "scorer-name-reserved"),
        "{b:#}"
    );
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[tokio::test]
async fn a_configuration_can_run_the_factory_at_another_git_ref() {
    // The factory lives in a subdirectory of its repository.
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().to_path_buf();
    let root = repo.join("factory");
    std::fs::create_dir_all(&root).unwrap();
    example_on_host(&root);
    git(&repo, &["init", "--quiet"]);
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "--quiet", "-m", "v1"]);
    let v1 = git(&repo, &["rev-parse", "HEAD"]);
    git(&repo, &["tag", "v1"]);
    let state = state_with(
        &root,
        Options {
            lease_seconds: 60,
            secrets: secrets(),
            ..Options::default()
        },
    );
    let app = server::app(state.clone());
    let argv = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    state
        .db()
        .put_executor("claude-code", &argv(&["claude", "--model", "{model}"]), "t")
        .unwrap();
    state
        .db()
        .put_executor("default", &argv(&["judge", "--model", "{model}"]), "t")
        .unwrap();

    // After v1, the implementer's instructions change, and a configuration runs v1.
    edit(
        &root.join("workers/implementer/worker.md"),
        "keep commits",
        "keep every commit",
    );
    edit(
        &root.join("benchmarks/implementation-bench/suite.yaml"),
        "  - name: opus\n",
        "  - name: v1\n    x-forge:\n      factoryRef: v1\n  - name: opus\n",
    );
    let (s, now) = post_as(
        &app,
        TOKEN,
        SUITE,
        json!({ "task": "dry-run-flag", "configuration": "sonnet" }),
    )
    .await;
    assert_eq!(s, 201, "{now:#}");
    // At v1 the suite has no `v1` configuration, but the trial plans from the live suite and runs
    // the factory as it was.
    let (s, old) = post_as(
        &app,
        TOKEN,
        SUITE,
        json!({ "task": "dry-run-flag", "configuration": "v1" }),
    )
    .await;
    assert_eq!(s, 201, "{old:#}");
    assert_matches_schema("BenchmarkTrial", &old);
    assert_eq!(old["record"]["factoryRef"], "v1");
    assert_eq!(old["record"]["factoryCommit"], v1);
    assert_ne!(old["record"]["snapshot"], now["record"]["snapshot"]);

    let (resp, run) = send_json(
        &app,
        authed(
            "GET",
            &format!("/factories/default/runs/{}", old["run"].as_str().unwrap()),
        )
        .body(Body::empty())
        .unwrap(),
    )
    .await;
    assert_eq!(resp.status(), 200);
    assert_eq!(run["snapshot"]["gitCommit"], v1, "{:#}", run["snapshot"]);

    // A run of another revision is not marked for its factory revision.
    let (resp, cmp) = send_json(
        &app,
        authed("GET", "/factories/default/benchmarks/implementation-bench/trials")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(resp.status(), 200);
    assert_eq!(row(&cmp, "dry-run-flag", "v1")["comparable"], true, "{cmp:#}");

    // A ref that names nothing is a diagnostic, and no run starts.
    edit(
        &root.join("benchmarks/implementation-bench/suite.yaml"),
        "factoryRef: v1",
        "factoryRef: v9",
    );
    let (s, b) = post_as(
        &app,
        TOKEN,
        SUITE,
        json!({ "task": "dry-run-flag", "configuration": "v1" }),
    )
    .await;
    assert_eq!(s, 422, "{b:#}");
    assert_eq!(b["diagnostics"][0]["rule"], "factory-ref");
    // The factory's own checkout is untouched.
    assert!(
        git(&repo, &["status", "--porcelain", "--", "factory/workers"])
            .ends_with("factory/workers/implementer/worker.md")
    );
    assert_eq!(git(&repo, &["rev-parse", "HEAD"]), v1);
}

fn enable_grounding(dir: &Path) {
    edit(
        &dir.join("factory.yaml"),
        "x-forge:\n",
        "scorerDefaults:\n  secrets: [GITHUB_TOKEN, ANTHROPIC_API_KEY]\nx-forge:\n  modelHosts:\n    default: [api.anthropic.com, github.com]\n",
    );
    edit(
        &dir.join("benchmarks/implementation-bench/suite.yaml"),
        "worker: implementer",
        "worker: implementer\nx-forge:\n  grounding: true",
    );
    edit(
        &dir.join("workers/implementer/worker.md"),
        "workerRole: implement",
        "workerRole: implement\nx-forge:\n  contribute: agent",
    );
}

#[tokio::test]
async fn grounding_rejects_a_host_runner_before_queuing_a_session() {
    let f = Forge::with(|dir| {
        example_on_host(dir);
        enable_grounding(dir);
    })
    .await;
    let (status, problem) = f.start_raw("dry-run-flag", "sonnet").await;
    assert_eq!(status, 422, "{problem:#}");
    assert!(problem.to_string().contains("grounding-runner"));
    assert!(f.claim().await.is_none());
}

#[tokio::test]
async fn grounding_claims_are_isolated_for_worker_and_judge() {
    use forge_core::tokens;
    let f = Forge::with(|dir| {
        copy_tree(&example(), dir);
        enable_grounding(dir);
    })
    .await;
    let token = "forge_rn_docker_0987654321";
    f.state
        .db()
        .put_runner_endpoint(DEFAULT, "linux", "docker", &tokens::hash(token), "TEST_TOKEN")
        .unwrap();
    let (status, reg) = post_as(
        &f.app,
        token,
        "/runners/register",
        json!({"machine":"isolation-test","provider":"docker","names":["linux"]}),
    )
    .await;
    assert_eq!(status, 200, "{reg:#}");
    let trial = f.start("sonnet").await;
    for kind in ["stage", "scorer"] {
        let (status, claim) = post_as(&f.app, token, "/sessions/claim", json!({"machineId":reg["machineId"]})).await;
        assert_eq!(status, 200, "{claim:#}");
        let s = &claim["session"];
        assert_eq!(s["kind"], kind, "{claim:#}");
        let packet = &s["packet"];
        assert_eq!(packet["grounding"], true);
        assert!(packet["contribute"].is_null() && packet["cloud"].is_null() && s["gitCredentials"].is_null());
        assert!(s["secrets"]["GITHUB_TOKEN"].is_null());
        assert!(s["secrets"]["ANTHROPIC_API_KEY"].is_string(), "{kind}");
        assert_eq!(packet["modelHosts"], json!(["api.anthropic.com"]));
        assert_eq!(packet["mcpServers"], json!({}));
        assert_eq!(packet["networkPolicy"]["allowedHosts"], json!([]));
        let result = if kind == "stage" {
            assert_eq!(packet["repositories"][0]["revision"], SHA);
            json!({"outputs":"Evidence from the pinned files."})
        } else {
            json!({"label":"pass"})
        };
        let (status, accepted) = post_as(
            &f.app,
            token,
            &format!("/sessions/{}/result", s["sessionId"].as_str().unwrap()),
            json!({"leaseId":s["leaseId"],"exitCode":0,"result":result}),
        )
        .await;
        assert_eq!(status, 200, "{accepted:#}");
        assert_eq!(accepted["outcome"], "accepted");
    }
    let run = f
        .get(&format!("/factories/default/runs/{}", trial["run"].as_str().unwrap()))
        .await;
    assert!(run["pullRequest"].is_null());
}
