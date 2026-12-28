use super::*;
use crate::server::{self, Config, Options};
use axum::extract::{Query, State};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::get};
use std::fs;
use std::sync::Mutex;

#[derive(Default)]
struct Pages {
    first: Vec<Value>,
    second: Vec<Value>,
    issues: Vec<Value>,
    limited: bool,
}

async fn events(
    State(pages): State<Arc<Mutex<Pages>>>,
    Query(query): Query<BTreeMap<String, String>>,
    headers: header::HeaderMap,
) -> Response {
    assert_eq!(headers[header::AUTHORIZATION], "Bearer fixture-pat");
    assert_eq!(query["per_page"], "100");
    let pages = pages.lock().unwrap();
    match query["page"].as_str() {
        "1" => (
            [
                (
                    "link",
                    "<https://api.github.com/repos/acme/widgets/events?page=2>; rel=\"next\"",
                ),
                ("x-poll-interval", "75"),
            ],
            Json(&pages.first),
        )
            .into_response(),
        "2" if pages.limited => (StatusCode::TOO_MANY_REQUESTS, [("retry-after", "90")]).into_response(),
        "2" => Json(&pages.second).into_response(),
        _ => panic!("unexpected event page"),
    }
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().map(Result::unwrap) {
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn open(path: &Path, factory: &Path) -> Arc<AppState> {
    let config = Config::build(None, None, Some(path.to_str().unwrap()), None, None, None).unwrap();
    let db = db::Db::open(path).unwrap();
    server::bootstrap_default(&db, factory).unwrap();
    db.put_executor("claude-code", &["claude".into()], "fixture").unwrap();
    AppState::with_options(
        config,
        db,
        Options {
            secrets: Arc::new(|name| match name {
                "FORGE_GITHUB_POLL_TOKEN" => Some("fixture-pat".into()),
                "ANTHROPIC_API_KEY" => Some("fixture-model-key".into()),
                _ => None,
            }),
            ..Options::default()
        },
    )
    .unwrap()
}

fn event(id: &str, time: i64, kind: &str, payload: Value) -> Value {
    json!({
        "id": id,
        "type": kind,
        "repo": { "id": 101 },
        "actor": { "login": "alice" },
        "created_at": chrono::DateTime::from_timestamp_millis(time).unwrap().to_rfc3339(),
        "payload": payload,
    })
}

fn issue(id: &str, time: i64, action: &str, label: &str) -> Value {
    event(
        id,
        time,
        "IssuesEvent",
        json!({
            "action": action,
            "issue": {
                "title": "A matching issue",
                "body": "Issue text is untrusted data",
                "labels": [{ "name": label }],
                // A payload repository can never override the subscription's repository.
                "html_url": "https://github.com/acme/widgets/issues/5"
            },
            "repository": { "full_name": "other/wrong" },
        }),
    )
}

fn issue_record(number: i64, time: i64, state: &str, label: &str) -> Value {
    let time = chrono::DateTime::from_timestamp_millis(time).unwrap().to_rfc3339();
    json!({
        "number": number, "created_at": time, "updated_at": time, "state": state,
        "title": "A matching issue", "body": "Issue text is untrusted data",
        "labels": [{ "name": label }]
    })
}

#[tokio::test]
async fn issue_scan_requires_all_pages() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let unavailable = Arc::new(AtomicBool::new(true));
    let app = Router::new()
        .route(
            "/repos/acme/widgets/issues",
            get(
                |State(unavailable): State<Arc<AtomicBool>>, Query(query): Query<BTreeMap<String, String>>| async move {
                    assert_eq!(query["state"], "all");
                    match query["page"].as_str() {
                        "1" => (
                            [("link", "<https://example.invalid/ignored>; rel=\"next\"")],
                            Json(vec![issue_record(1, 1000, "open", "triage")]),
                        )
                            .into_response(),
                        "2" if unavailable.load(Ordering::Relaxed) => StatusCode::SERVICE_UNAVAILABLE.into_response(),
                        "2" => Json(vec![issue_record(2, 2000, "closed", "triage")]).into_response(),
                        _ => panic!("unexpected issue page"),
                    }
                },
            ),
        )
        .with_state(unavailable.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut poller = Poller {
        http: codehost::client(),
        api,
        interval: INTERVAL,
        backoff: Duration::ZERO,
    };
    assert!(poller.fetch_issues("acme/widgets", "fixture").await.is_err());
    unavailable.store(false, Ordering::Relaxed);
    assert_eq!(poller.fetch_issues("acme/widgets", "fixture").await.unwrap().len(), 2);
    server.abort();
}

fn deliveries(state: &AppState) -> Vec<(String, String)> {
    let db = state.db();
    db.conn_ref()
        .prepare("SELECT event, status FROM webhook_deliveries ORDER BY rowid")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[tokio::test]
async fn poll_retries_a_failed_page_and_dispatches_normal_github_triggers_across_restarts() {
    let workspace = tempfile::tempdir().unwrap();
    let path = workspace.path().join("forge.sqlite");
    let factory = workspace.path().join("factory");
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/spec-driven"),
        &factory,
    );
    let spec = factory.join("factory.yaml");
    let contents = fs::read_to_string(&spec)
        .unwrap()
        .replace(
            "    name: widgets-docs",
            "    name: widgets-docs\n    codeForge: gitlab",
        )
        .replace("\n  runner: linux\n", "\n");
    fs::write(spec, contents).unwrap();
    let automation = factory.join("automations/from-github");
    fs::create_dir_all(&automation).unwrap();
    fs::write(
        automation.join("automation.md"),
        r#"---
stage: intake
triggers:
  - provider: github
    event: issue_created
    filter:
      repos: [ACME/widgets]
      labels:
        in: [triage]
  - provider: github
    event: pull_request_opened
    filter:
      base_branches: [main]
      pr_numbers: [12]
---
Triage this GitHub event.
"#,
    )
    .unwrap();

    let pages = Arc::new(Mutex::new(Pages::default()));
    let app = Router::new()
        .route(
            "/repos/acme/widgets",
            get(|| async { Json(json!({ "id": 101, "full_name": "acme/widgets", "default_branch": "main" })) }),
        )
        .route("/repos/acme/widgets/events", get(events))
        .route(
            "/repos/acme/widgets/issues",
            get(
                |State(pages): State<Arc<Mutex<Pages>>>, Query(query): Query<BTreeMap<String, String>>| async move {
                    assert_eq!(query["state"], "all");
                    assert_eq!(query["direction"], "asc");
                    Json(pages.lock().unwrap().issues.clone())
                },
            ),
        )
        .with_state(pages.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
    let server_task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut poller = Poller {
        http: codehost::client(),
        api,
        interval: INTERVAL,
        backoff: Duration::ZERO,
    };

    let state = open(&path, &factory);
    let baseline = state.now();
    let historical = issue("1", baseline - 1_000, "opened", "triage");
    pages.lock().unwrap().first = vec![historical.clone()];
    poller.sweep(&state).await.unwrap();
    assert!(deliveries(&state).is_empty());
    assert_eq!(poller.interval, Duration::from_secs(75));
    let previous_scan = state
        .db()
        .conn_ref()
        .query_row("SELECT scanned_at FROM github_poll_state", [], |r| r.get::<_, i64>(0))
        .unwrap();

    state.advance_clock(60_000);
    {
        let mut pages = pages.lock().unwrap();
        pages.first = vec![
            issue("3", baseline + 3_000, "opened", "unmatched"),
            issue("2", baseline + 2_000, "opened", "triage"),
        ];
        pages.second = vec![historical];
        pages.issues = vec![
            issue_record(3, baseline + 3_000, "open", "unmatched"),
            issue_record(2, baseline - 10_000, "open", "triage"),
        ];
        pages.limited = true;
    }
    assert!(poller.sweep(&state).await.is_err());
    assert_eq!(poller.backoff, Duration::from_secs(90));
    assert!(deliveries(&state).is_empty());
    assert_eq!(
        state
            .db()
            .conn_ref()
            .query_row("SELECT scanned_at FROM github_poll_state", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        previous_scan
    );

    drop(state);
    let state = open(&path, &factory);
    state.advance_clock(120_000);
    {
        let mut pages = pages.lock().unwrap();
        pages.limited = false;
        pages.second.push(event(
            "4",
            baseline + 4_000,
            "PullRequestEvent",
            json!({
                "action": "opened", "number": 12,
                "pull_request": { "title": "PR", "body": "Review this diff", "base": { "ref": "main" } }
            }),
        ));
    }
    poller.sweep(&state).await.unwrap();
    let expected = vec![
        ("issue_created".into(), "dispatched".into()),
        ("issue_created".into(), "no-match".into()),
        ("pull_request_opened".into(), "dispatched".into()),
    ];
    assert_eq!(deliveries(&state), expected);
    poller.sweep(&state).await.unwrap();
    assert_eq!(deliveries(&state), expected);
    let db = state.db();
    let packet: String = db
        .conn_ref()
        .query_row("SELECT packet FROM sessions ORDER BY rowid LIMIT 1", [], |r| r.get(0))
        .unwrap();
    let packet: Value = serde_json::from_str(&packet).unwrap();
    assert_eq!(packet["materials"]["delivery"]["body"], "Issue text is untrusted data");
    assert_eq!(packet["networkPolicy"], json!({}));
    assert_eq!(packet["modelHosts"], json!(["api.anthropic.com"]));
    assert_eq!(packet["repositories"].as_array().unwrap().len(), 1);
    server_task.abort();
}

#[test]
fn closes_and_merges_keep_distinct_trigger_names_and_pushes_are_default_branch_only() {
    let repo = Repository {
        id: 101,
        full_name: "acme/widgets".into(),
        default_branch: "main".into(),
    };
    let map = |id, kind, payload| {
        let activity = serde_json::from_value(event(id, 0, kind, payload)).unwrap();
        normalize(&repo, &activity).unwrap()
    };
    assert!(map("1", "IssuesEvent", json!({"action":"closed", "issue": {}})).is_none());
    let pr = |id, action, merged| {
        map(
            id,
            "PullRequestEvent",
            json!({
                "action": action, "pull_request": { "number": 7, "merged": merged },
            }),
        )
        .unwrap()
    };
    assert_eq!(pr("2", "closed", false).name, "pull_request_closed");
    let merged = pr("3", "closed", true);
    assert_eq!(merged.name, "pull_request_merged");
    assert_eq!(merged.delivery_id, pr("4", "merged", true).delivery_id);
    let push = |branch, head: String| {
        map(
            "5",
            "PushEvent",
            json!({
                "ref": branch, "before": "a".repeat(40), "head": head,
            }),
        )
    };
    assert!(push("refs/heads/topic", "b".repeat(40)).is_none());
    assert!(push("refs/heads/main", "0".repeat(40)).is_none());
    let event = push("refs/heads/main", "b".repeat(40)).unwrap();
    assert_eq!(event.name, "push");
    assert_eq!(event.payload["after"], "b".repeat(40));
}

#[test]
fn issue_scans_persist_ordered_changes_and_reset_only_one_subscription() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("cache.sqlite");
    let mut db = db::Db::open(&database).unwrap();
    let factory = dir.path().join("factory");
    fs::create_dir(&factory).unwrap();
    server::bootstrap_default(&db, &factory).unwrap();
    let root = db.factory("default").unwrap().unwrap().source;
    let repo = Repository {
        id: 101,
        full_name: "acme/widgets".into(),
        default_branch: "main".into(),
    };
    let other = Repository {
        id: 202,
        full_name: "acme/other".into(),
        default_branch: "main".into(),
    };
    let oldest = issue_record(7, 1_000, "open", "triage");
    let newest = issue_record(3, 2_000, "open", "triage");
    let mut pull = issue_record(2, 500, "open", "triage");
    pull["pull_request"] = json!({});
    let closed = issue_record(1, 0, "closed", "triage");
    let reset = |db: &mut db::Db, repo: &Repository| {
        let tx = db.conn().transaction().unwrap();
        let count = issues::reset(&tx, "default", &root, &repo.full_name, 10_000).unwrap();
        tx.commit().unwrap();
        count
    };
    let scan = |db: &mut db::Db, repo: &Repository, generation, entries| {
        let subscription = Subscription {
            factory: db.factory("default").unwrap().unwrap(),
            issue_generation: generation,
        };
        let entries = issues::Issue::list(entries).unwrap();
        let tx = db.conn().transaction().unwrap();
        let mut out = Vec::new();
        issues::apply(&tx, &subscription, &repo.full_name, repo, &entries, |event| {
            out.push((
                event.name,
                event.payload["issue"]["number"].as_i64().unwrap(),
                event.delivery_id,
            ));
            Ok(())
        })
        .unwrap();
        tx.commit().unwrap();
        out
    };
    assert_eq!(reset(&mut db, &repo), 0);
    assert_eq!(reset(&mut db, &other), 0);
    let initial = scan(&mut db, &repo, 1, vec![newest.clone(), oldest.clone(), pull, closed]);
    assert_eq!(
        initial
            .iter()
            .map(|(name, number, _)| (name.as_str(), *number))
            .collect::<Vec<_>>(),
        [("issue_created", 7), ("issue_created", 3)]
    );
    assert_eq!(scan(&mut db, &other, 1, vec![oldest.clone()]).len(), 1);
    drop(db);
    let mut db = db::Db::open(&database).unwrap();
    assert!(scan(&mut db, &repo, 1, vec![oldest.clone(), newest.clone()]).is_empty());
    let mut edited = oldest.clone();
    edited["body"] = json!("Revised requirements");
    assert_eq!(scan(&mut db, &repo, 1, vec![edited.clone()])[0].0, "issue_updated");
    edited["state"] = json!("closed");
    assert_eq!(scan(&mut db, &repo, 1, vec![edited.clone()])[0].0, "issue_closed");
    edited["state"] = json!("open");
    assert_eq!(scan(&mut db, &repo, 1, vec![edited.clone()])[0].0, "issue_reopened");
    assert_eq!(reset(&mut db, &repo), 3);
    assert!(scan(&mut db, &other, 1, vec![oldest]).is_empty());
    assert!(scan(&mut db, &repo, 1, vec![edited.clone()]).is_empty());
    let replay = scan(&mut db, &repo, 2, vec![edited]);
    assert_eq!((&*replay[0].0, replay[0].1), ("issue_created", 7));
    assert_ne!(replay[0].2, initial[0].2);
}
