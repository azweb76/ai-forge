//! Phase 10 done-when checks: repository policy, code hosts, scoped credentials, contributions
//! and pull requests, against a fake GitHub API served by the test.

mod common;

use axum::Router;
use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::IntoResponse;
use common::*;
use forge_core::server::{self, AppState, Options};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, Mutex};

// ---- a fake GitHub -------------------------------------------------------------------------

#[derive(Default)]
struct Hub {
    calls: Vec<(String, String, Value, String)>,
    /// Owners the app is installed for.
    installed: Vec<String>,
    forks: Vec<String>,
    /// Open pull requests: (repo full name, number, head "owner:branch", state, merged).
    pulls: Vec<(String, i64, String, String, bool)>,
    deleted: Vec<String>,
    opt_out: Vec<String>,
}

type Shared = Arc<Mutex<Hub>>;

async fn hub(
    State(h): State<Shared>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: String,
) -> axum::response::Response {
    let path = uri.path().to_string();
    let query = uri.query().unwrap_or("").to_string();
    let auth = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let b: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    let mut g = h.lock().unwrap();
    g.calls
        .push((method.to_string(), format!("{path}?{query}"), b.clone(), auth.clone()));
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let ok = |v: Value| (StatusCode::OK, axum::Json(v)).into_response();
    let not_found = || (StatusCode::NOT_FOUND, axum::Json(json!({ "message": "Not Found" }))).into_response();
    match (method.as_str(), parts.as_slice()) {
        ("GET", ["repos", owner, _, "installation"]) => {
            assert!(
                auth.starts_with("Bearer ey"),
                "the installation lookup uses the app JWT"
            );
            if g.installed.iter().any(|o| o == owner) {
                ok(json!({ "id": 7 }))
            } else {
                not_found()
            }
        }
        ("POST", ["app", "installations", "7", "access_tokens"]) => {
            let repo = b["repositories"][0].as_str().unwrap_or("").to_string();
            let perm = b["permissions"]["contents"].as_str().unwrap_or("").to_string();
            let pr = if b["permissions"]["pull_requests"].is_null() {
                ""
            } else {
                "+pr"
            };
            (
                StatusCode::CREATED,
                axum::Json(json!({ "token": format!("ghs_{repo}_{perm}{pr}"), "expires_at": "2030-01-01T00:00:00Z" })),
            )
                .into_response()
        }
        ("GET", ["app", "installations"]) => ok(json!([{ "id": 7, "account": { "login": "acme" } }])),
        ("GET", ["installation", "repositories"]) => {
            assert!(
                auth.starts_with("Bearer ghs_"),
                "installation repositories use an installation token"
            );
            ok(json!({ "repositories": [found("acme", "widgets", false), found("acme", "gears", false)] }))
        }
        ("GET", ["user", "repos"]) => ok(json!([
            found("acme", "tools", true),
            found("nobody", "x", true),
            found("acme", "secrets-vault", true),
        ])),
        ("GET", ["search", "repositories"]) => {
            ok(json!({ "items": [found("other", "toolkit", false), found("acme", "tools", true)] }))
        }
        ("GET", ["users", name]) => ok(json!({ "login": name, "type": "Organization" })),
        ("GET", ["user"]) => ok(json!({ "login": "forge-bot" })),
        ("GET", ["repos", owner, name, "contents", ..]) => {
            if g.opt_out.iter().any(|r| *r == format!("{owner}/{name}")) {
                ok(json!({ "encoding": "base64", "content": "Y29udHJpYnV0aW9uczogbm9uZQo=" }))
            } else {
                not_found()
            }
        }
        ("POST", ["repos", owner, name, "forks"]) => {
            let ns = b["organization"].as_str().unwrap_or("forge-bot").to_string();
            g.forks.push(format!("{ns}/{name} from {owner}/{name}"));
            (
                StatusCode::ACCEPTED,
                axum::Json(json!({ "full_name": format!("{ns}/{name}") })),
            )
                .into_response()
        }
        ("POST", ["repos", _, _, "merge-upstream"]) => ok(json!({})),
        ("GET", ["repos", _, _, "compare", _]) => ok(json!({ "ahead_by": 1 })),
        ("GET", ["repos", owner, name, "pulls"]) => {
            let full = format!("{owner}/{name}");
            let head = query
                .split('&')
                .find_map(|kv| kv.strip_prefix("head="))
                .map(|h| h.replace("%3A", ":").replace("%2F", "/"))
                .unwrap_or_default();
            let list: Vec<Value> = g
                .pulls
                .iter()
                .filter(|p| p.0 == full && p.2 == head && p.3 == "open")
                .map(|p| json!({ "number": p.1, "html_url": format!("https://github.com/{}/pull/{}", p.0, p.1), "state": "open" }))
                .collect();
            ok(Value::Array(list))
        }
        ("POST", ["repos", owner, name, "pulls"]) => {
            let full = format!("{owner}/{name}");
            let n = g.pulls.len() as i64 + 1;
            let head = b["head"].as_str().unwrap_or("").to_string();
            let head = if head.contains(':') {
                head
            } else {
                format!("{owner}:{head}")
            };
            g.pulls.push((full.clone(), n, head, "open".into(), false));
            (
                StatusCode::CREATED,
                axum::Json(
                    json!({ "number": n, "html_url": format!("https://github.com/{full}/pull/{n}"), "state": "open" }),
                ),
            )
                .into_response()
        }
        ("PATCH", ["repos", owner, name, "pulls", n]) => {
            let full = format!("{owner}/{name}");
            if b["state"] == "closed"
                && let Some(p) = g.pulls.iter_mut().find(|p| p.0 == full && p.1.to_string() == *n)
            {
                p.3 = "closed".into();
            }
            ok(
                json!({ "number": n.parse::<i64>().unwrap(), "html_url": format!("https://github.com/{full}/pull/{n}"), "state": "open" }),
            )
        }
        ("GET", ["repos", owner, name, "pulls", n, "reviews"]) => {
            let _ = (owner, name, n);
            ok(json!([]))
        }
        ("GET", ["repos", owner, name, "pulls", n]) => {
            let full = format!("{owner}/{name}");
            match g.pulls.iter().find(|p| p.0 == full && p.1.to_string() == *n) {
                Some(p) => ok(
                    json!({ "number": p.1, "html_url": format!("https://github.com/{full}/pull/{n}"),
                                      "state": p.3, "merged": p.4 }),
                ),
                None => not_found(),
            }
        }
        ("POST", ["repos", _, _, "issues", _, "labels"]) => ok(json!([])),
        ("DELETE", ["repos", owner, name, "git", "refs", "heads", rest @ ..]) => {
            g.deleted.push(format!("{owner}/{name}:{}", rest.join("/")));
            StatusCode::NO_CONTENT.into_response()
        }
        ("GET", ["repos", owner, name]) => {
            let full = format!("{owner}/{name}");
            if owner.starts_with("forge-bot") && !g.forks.iter().any(|f| f.starts_with(&full)) {
                return not_found();
            }
            ok(
                json!({ "full_name": full, "name": name, "owner": { "login": owner }, "default_branch": "main",
                       "permissions": { "push": false } }),
            )
        }
        _ => (
            StatusCode::NOT_IMPLEMENTED,
            axum::Json(json!({ "message": format!("fake GitHub has no {method} {path}") })),
        )
            .into_response(),
    }
}

/// A repository as GitHub's list and search answers give it.
fn found(owner: &str, name: &str, push: bool) -> Value {
    json!({ "name": name, "owner": { "login": owner }, "private": false, "default_branch": "main",
            "html_url": format!("https://github.com/{owner}/{name}"), "permissions": { "push": push } })
}

async fn start_hub(h: Shared) -> String {
    let app = Router::new().fallback(hub).with_state(h);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

fn app_key() -> Option<String> {
    let out = std::process::Command::new("openssl")
        .args(["genrsa", "-traditional", "2048"])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    out.status.success().then(|| String::from_utf8(out.stdout).unwrap())
}

// ---- the factory ---------------------------------------------------------------------------

const FACTORY: &str = r#"schemaVersion: "0.1"
name: Contributions
codeForges: [github]
repositories:
  - owner: acme
    name: widgets
workerDefaults:
  harness:
    type: claude-code
    model: sonnet
x-forge:
  repositoryPolicy:
    allow: ["github.com/acme/*", "github.com/other/*"]
    deny: ["github.com/acme/secrets-*"]
    maxOpenContributions: 1
blueprint:
  worker: foreman
  start:
    to: implement
  stages:
    implement:
      worker: implementer
      outputs: The change.
      prompt: Make the change.
      to: handoff
    handoff:
      worker: foreman
      outputs: The pull request.
      prompt: Hand off.
      x-forge:
        openPullRequest:
          labels: [forge]
      to: end
"#;

fn write_factory(dir: &Path) {
    std::fs::write(dir.join("factory.yaml"), FACTORY).unwrap();
    for (w, front) in [
        ("foreman", "description: Drives the run.\nworkerRole: foreman\n"),
        (
            "implementer",
            "description: Writes the change.\nworkerRole: implement\nx-forge:\n  contribute: true\n",
        ),
    ] {
        std::fs::create_dir_all(dir.join("workers").join(w)).unwrap();
        std::fs::write(
            dir.join("workers").join(w).join("worker.md"),
            format!("---\n{front}---\nDo the work.\n"),
        )
        .unwrap();
    }
}

struct Forge {
    _dir: tempfile::TempDir,
    state: Arc<AppState>,
    app: Router,
    machine: String,
    hub: Shared,
    api: String,
}

async fn post(app: &Router, token: &str, uri: &str, body: Value) -> (u16, Value) {
    send_as(app, token, "POST", uri, body).await
}

async fn send_as(app: &Router, token: &str, method: &str, uri: &str, body: Value) -> (u16, Value) {
    let req = request(method, uri)
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(if body.is_null() {
            Body::empty()
        } else {
            Body::from(body.to_string())
        })
        .unwrap();
    let (resp, v) = send_json(app, req).await;
    (resp.status().as_u16(), v)
}

async fn get(app: &Router, uri: &str) -> (u16, Value) {
    let (resp, v) = send_json(app, authed("GET", uri).body(Body::empty()).unwrap()).await;
    (resp.status().as_u16(), v)
}

impl Forge {
    async fn new(key: Option<String>) -> Forge {
        install_tls_provider();
        let dir = tempfile::tempdir().unwrap();
        write_factory(dir.path());
        let key = key.unwrap_or_default();
        let state = state_with(
            dir.path(),
            Options {
                lease_seconds: 60,
                secrets: Arc::new(move |n: &str| match n {
                    "APP_KEY" => Some(key.clone()),
                    "BOT_TOKEN" => Some("ghp_bot_user_token".into()),
                    _ => None,
                }),
                ..Options::default()
            },
        );
        let argv: Vec<String> = ["claude", "--model", "{model}"].iter().map(|s| s.to_string()).collect();
        state.db().put_executor("claude-code", &argv, "test").unwrap();
        let app = server::app(state.clone());
        let (st, reg) = post(
            &app,
            RUNNER_TOKEN,
            "/runners/register",
            json!({ "machine": "box", "names": ["host"], "provider": "host" }),
        )
        .await;
        assert_eq!(st, 200, "{reg:#}");
        let hub: Shared = Default::default();
        hub.lock().unwrap().installed.push("acme".into());
        let api = start_hub(hub.clone()).await;
        Forge {
            _dir: dir,
            state,
            app,
            machine: reg["machineId"].as_str().unwrap().to_string(),
            hub,
            api,
        }
    }

    async fn put_github(&self, extra: Value) -> Value {
        let mut spec = json!({
            "kind": "github",
            "apiUrl": self.api,
            "cloneUrl": "file:///nowhere/{owner}/{name}.git",
            "auth": { "githubApp": { "appId": 42, "privateKeySecretName": "APP_KEY" },
                      "pullRequestUser": { "secretName": "BOT_TOKEN" } },
        });
        if let (Some(s), Some(e)) = (spec.as_object_mut(), extra.as_object()) {
            s.extend(e.clone());
        }
        let (st, v) = send_as(&self.app, TOKEN, "PUT", "/code-hosts/github.com", spec).await;
        assert!(st == 200 || st == 201, "{v:#}");
        assert_matches_schema("CodeHost", &v);
        v
    }

    async fn create(&self, repos: Value) -> (u16, Value) {
        post(
            &self.app,
            TOKEN,
            "/factories/default/runs",
            json!({ "intent": "Fix the flaky test", "repositories": repos }),
        )
        .await
    }

    async fn claim(&self) -> Option<Value> {
        let (st, body) = post(
            &self.app,
            RUNNER_TOKEN,
            "/sessions/claim",
            json!({ "machineId": self.machine }),
        )
        .await;
        assert_eq!(st, 200, "{body:#}");
        assert_matches_schema("ClaimResponse", &body);
        body["claimed"].as_bool().unwrap().then(|| body["session"].clone())
    }

    async fn submit(&self, s: &Value, extra: Value) -> Value {
        let mut b = json!({ "leaseId": s["leaseId"], "exitCode": 0 });
        if let (Some(o), Some(e)) = (b.as_object_mut(), extra.as_object()) {
            o.extend(e.clone());
        }
        let (st, v) = post(
            &self.app,
            RUNNER_TOKEN,
            &format!("/sessions/{}/result", s["sessionId"].as_str().unwrap()),
            b,
        )
        .await;
        assert_eq!(st, 200, "{v:#}");
        v
    }

    /// Claims sessions until one is a stage session on `stage`, routing the run along the way.
    async fn until_stage(&self, stage: &str) -> Value {
        for _ in 0..10 {
            let s = self.claim().await.expect("a session is ready");
            if s["kind"] == "stage" && s["stage"] == stage {
                return s;
            }
            let next = s["packet"]["edges"][0]["stage"].as_str().unwrap_or("end").to_string();
            let r = if s["kind"] == "routing" {
                json!({ "next": next })
            } else {
                json!({ "outputs": "done", "next": next })
            };
            self.submit(&s, json!({ "result": r })).await;
        }
        panic!("no stage session on {stage}");
    }

    async fn run(&self, id: &str) -> Value {
        let (st, v) = get(&self.app, &format!("/factories/default/runs/{id}")).await;
        assert_eq!(st, 200, "{v:#}");
        assert_matches_schema("Run", &v);
        v
    }
}

fn diag(v: &Value) -> String {
    v["diagnostics"].to_string()
}

// ---- policy ----------------------------------------------------------------------------------

#[tokio::test]
async fn the_policy_decides_which_repositories_a_run_may_target() {
    let f = Forge::new(None).await;
    // Allowed by github.com/acme/*.
    let (st, run) = f.create(json!([{ "url": "https://github.com/acme/tools" }])).await;
    assert_eq!(st, 201, "{run:#}");
    let tools = run["repositories"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "tools")
        .unwrap()
        .clone();
    assert_eq!(tools["host"], "github.com");
    assert_eq!(tools["policy"], "allowed by `github.com/acme/*`");
    assert_eq!(tools["write"], "auto");
    // The listed repository is always prepared.
    assert!(
        run["repositories"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["name"] == "widgets")
    );
    // Denied.
    let (st, v) = f
        .create(json!([{ "host": "github.com", "owner": "acme", "name": "secrets-vault" }]))
        .await;
    assert_eq!(st, 422);
    assert!(diag(&v).contains("deny"), "{v:#}");
    // Matches nothing.
    let (st, v) = f.create(json!([{ "url": "https://github.com/nobody/x" }])).await;
    assert_eq!(st, 422);
    assert!(diag(&v).contains("matches nothing"), "{v:#}");
    // Unknown host.
    let (st, v) = f.create(json!([{ "url": "https://git.unknown.example/a/b" }])).await;
    assert_eq!(st, 422);
    assert!(diag(&v).contains("not a known code host"), "{v:#}");
    // A listed repository by owner and name still works, and an unlisted one by owner and name does not.
    let (st, _) = f.create(json!([{ "owner": "acme", "name": "widgets" }])).await;
    assert_eq!(st, 201);
    let (st, v) = f.create(json!([{ "owner": "acme", "name": "tools" }])).await;
    assert_eq!(st, 422, "{v:#}");
}

#[tokio::test]
async fn code_hosts_are_listed_put_and_checked() {
    let f = Forge::new(None).await;
    let (st, v) = get(&f.app, "/code-hosts").await;
    assert_eq!(st, 200);
    assert_matches_schema("CodeHostList", &v);
    let names: Vec<&str> = v["hosts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["host"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["github.com", "gitlab.com", "bitbucket.org"]);
    // forkNamespace on GitHub needs a pull request user.
    let (st, v) = send_as(
        &f.app,
        TOKEN,
        "PUT",
        "/code-hosts/github.com",
        json!({ "kind": "github", "forkNamespace": "forge-bot", "auth": { "token": { "secretName": "BOT_TOKEN" } } }),
    )
    .await;
    assert_eq!(st, 400, "{v:#}");
    assert!(v["detail"].as_str().unwrap().contains("pullRequestUser"));
    // A token host: checked against /user, values never returned.
    let (st, v) = send_as(
        &f.app,
        TOKEN,
        "PUT",
        "/code-hosts/github.com",
        json!({ "kind": "github", "apiUrl": f.api, "auth": { "token": { "secretName": "BOT_TOKEN" } } }),
    )
    .await;
    assert_eq!(st, 201, "{v:#}");
    assert_eq!(v["check"]["user"], "forge-bot");
    assert!(!v.to_string().contains("ghp_bot_user_token"));
    assert_eq!(v["source"], "registry");
    // An operator token cannot put a host.
    let (st, _) = send_as(
        &f.app,
        "not-a-token",
        "PUT",
        "/code-hosts/x.example.com",
        json!({ "kind": "git" }),
    )
    .await;
    assert_eq!(st, 401);
    let (st, v) = send_as(&f.app, TOKEN, "DELETE", "/code-hosts/github.com", Value::Null).await;
    assert_eq!(st, 200, "{v:#}");
    let (st, _) = send_as(&f.app, TOKEN, "DELETE", "/code-hosts/github.com", Value::Null).await;
    assert_eq!(st, 404);
}

#[tokio::test]
async fn the_repository_picker_lists_and_searches_with_the_policy() {
    let f = Forge::new(None).await;
    // No credential and not a local forge serve: nothing the credential reaches, and the
    // host's search is asked without one.
    let (st, v) = send_as(
        &f.app,
        TOKEN,
        "PUT",
        "/code-hosts/github.com",
        json!({ "kind": "github", "apiUrl": f.api, "auth": {} }),
    )
    .await;
    assert_eq!(st, 201, "{v:#}");
    let (st, v) = get(&f.app, "/factories/default/repository-search").await;
    assert_eq!(st, 200, "{v:#}");
    assert_matches_schema("RepositorySearch", &v);
    assert_eq!(v["credential"], "none");
    assert_eq!(v["forgeCanPush"], false);
    assert_eq!(v["repositories"], json!([]));
    // A token host: the token's own repositories, each with the policy's answer.
    let (st, v) = send_as(
        &f.app,
        TOKEN,
        "PUT",
        "/code-hosts/github.com",
        json!({ "kind": "github", "apiUrl": f.api, "auth": { "token": { "secretName": "BOT_TOKEN" } } }),
    )
    .await;
    assert_eq!(st, 200, "{v:#}");
    let (st, v) = get(&f.app, "/factories/default/repository-search").await;
    assert_eq!(st, 200, "{v:#}");
    assert_matches_schema("RepositorySearch", &v);
    assert_eq!(v["credential"], "token");
    assert_eq!(v["forgeCanPush"], true);
    let rows: Vec<(String, bool, String)> = v["repositories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                format!("{}/{}", r["owner"].as_str().unwrap(), r["name"].as_str().unwrap()),
                r["allowed"].as_bool().unwrap(),
                r["reason"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert_eq!(
        rows[0],
        ("acme/tools".into(), true, "allowed by `github.com/acme/*`".into())
    );
    assert!(!rows[1].1);
    assert!(rows[1].2.contains("matches nothing"), "{rows:?}");
    assert!(rows[2].2.contains("deny"), "{rows:?}");
    assert!(!v.to_string().contains("ghp_bot_user_token"));
    // A query filters the token's repositories, then adds the host's search.
    let (_, v) = get(&f.app, "/factories/default/repository-search?q=tool").await;
    let names: Vec<&str> = v["repositories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["tools", "toolkit"]);
    let search = f
        .hub
        .lock()
        .unwrap()
        .calls
        .iter()
        .rev()
        .find(|c| c.1.starts_with("/search/"))
        .cloned()
        .unwrap();
    assert_eq!(search.1, "/search/repositories?q=tool&per_page=30");
    assert_eq!(search.3, "Bearer ghp_bot_user_token");
    // An exact name comes first; a listed repository says so.
    let (_, v) = get(
        &f.app,
        "/factories/default/repository-search?q=https%3A%2F%2Fgithub.com%2Facme%2Fwidgets",
    )
    .await;
    assert_eq!(v["repositories"][0]["name"], "widgets");
    assert_eq!(v["repositories"][0]["reason"], "listed in factory.yaml repositories");
    // A host Forge cannot search, and one it does not know.
    let (st, v) = get(&f.app, "/factories/default/repository-search?host=bitbucket.org").await;
    assert_eq!(st, 422, "{v:#}");
    let (st, _) = get(&f.app, "/factories/default/repository-search?host=nowhere.example").await;
    assert_eq!(st, 404);
}

#[tokio::test]
async fn the_repository_picker_lists_an_apps_installations() {
    let Some(key) = app_key() else {
        eprintln!("openssl is not installed; skipping");
        return;
    };
    let f = Forge::new(Some(key)).await;
    f.put_github(json!({})).await;
    let (st, v) = get(&f.app, "/factories/default/repository-search").await;
    assert_eq!(st, 200, "{v:#}");
    assert_matches_schema("RepositorySearch", &v);
    assert_eq!(v["credential"], "githubApp");
    let names: Vec<&str> = v["repositories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["widgets", "gears"]);
    assert!(
        v["repositories"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["canPush"] == true && r["allowed"] == true)
    );
}

// ---- credentials, push and pull request -----------------------------------------------------

#[tokio::test]
async fn a_managed_contribution_gets_a_scoped_token_and_one_pull_request() {
    let Some(key) = app_key() else {
        eprintln!("openssl is not installed; skipping");
        return;
    };
    let f = Forge::new(Some(key)).await;
    f.put_github(json!({})).await;
    let (st, run) = f.create(json!([{ "url": "https://github.com/acme/tools" }])).await;
    assert_eq!(st, 201, "{run:#}");
    let id = run["id"].as_str().unwrap().to_string();
    let branch = format!("forge/{id}");

    let s = f.until_stage("implement").await;
    assert_eq!(
        s["packet"]["contribute"],
        json!({ "mode": "managed", "branch": branch })
    );
    let creds = s["gitCredentials"].as_array().expect("git credentials");
    let tools = creds.iter().find(|c| c["name"] == "tools").unwrap();
    // A token for that one repository, with contents: write and no pull request permission.
    assert_eq!(tools["push"]["token"], "ghs_tools_write");
    assert_eq!(tools["push"]["branch"], branch);
    assert_eq!(tools["push"]["mode"], "direct");
    assert_eq!(tools["push"]["base"], "main");
    // The agent receives no write token.
    assert!(s["secrets"].as_object().unwrap().is_empty(), "{:#}", s["secrets"]);
    let calls = f.hub.lock().unwrap().calls.clone();
    // The session's token asked for contents: write and nothing more. (The server's own API
    // calls use a separate installation token, which never leaves the server.)
    assert!(calls.iter().any(|c| c.1.contains("access_tokens")
        && c.2["repositories"] == json!(["tools"])
        && c.2["permissions"] == json!({ "contents": "write", "metadata": "read" })));

    // The runner pushed the branch.
    f.submit(
        &s,
        json!({
            "result": { "outputs": "Fixed it." },
            "pushed": [{ "host": "github.com", "owner": "acme", "name": "tools", "branch": branch, "headCommit": "abc123" }],
        }),
    )
    .await;
    let r = f.run(&id).await;
    let c = r["contributions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["repository"]["name"] == "tools")
        .unwrap()
        .clone();
    assert_eq!(
        (c["state"].as_str(), c["headCommit"].as_str()),
        (Some("pushed"), Some("abc123"))
    );

    // The handoff stage opens one pull request through the API, labelled.
    let h = f.until_stage("handoff").await;
    assert!(
        h["packet"].get("contribute").is_none(),
        "the foreman does not contribute"
    );
    f.submit(
        &h,
        json!({ "result": { "outputs": "Ready.", "pullRequest": { "title": "Fix the flaky test", "body": "Retries the fetch." } } }),
    )
    .await;
    let r = f.run(&id).await;
    let c = r["contributions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["repository"]["name"] == "tools")
        .unwrap()
        .clone();
    assert_eq!(c["state"], "open", "{c:#}");
    assert_eq!(c["pullRequest"]["url"], "https://github.com/acme/tools/pull/1");
    assert_eq!(r["pullRequest"], "https://github.com/acme/tools/pull/1");
    let calls = f.hub.lock().unwrap().calls.clone();
    let open = calls
        .iter()
        .find(|c| c.0 == "POST" && c.1.starts_with("/repos/acme/tools/pulls?"))
        .unwrap();
    assert_eq!(open.2["head"], branch);
    assert_eq!(open.2["title"], "Fix the flaky test");
    assert!(open.2["body"].as_str().unwrap().starts_with("Retries the fetch."));
    assert!(open.2["body"].as_str().unwrap().contains(&id));
    assert!(
        calls
            .iter()
            .any(|c| c.1.starts_with("/repos/acme/tools/issues/1/labels"))
    );
    // widgets got no commits, so no request for it.
    assert!(
        !calls
            .iter()
            .any(|c| c.0 == "POST" && c.1.starts_with("/repos/acme/widgets/pulls"))
    );

    // Opening again updates the same request: nothing new is opened.
    forge_core::contrib::open_pending(&f.state, None).await;
    {
        let db = f.state.db();
        db.conn_ref()
            .execute("UPDATE contributions SET pr_wanted = 1 WHERE run_id = ?1", [&id])
            .unwrap();
    }
    forge_core::contrib::open_pending(&f.state, Some(id.clone())).await;
    let calls = f.hub.lock().unwrap().calls.clone();
    assert_eq!(
        calls
            .iter()
            .filter(|c| c.0 == "POST" && c.1.starts_with("/repos/acme/tools/pulls?"))
            .count(),
        1,
        "{:#?}",
        calls.iter().map(|c| format!("{} {}", c.0, c.1)).collect::<Vec<_>>()
    );
    assert!(
        calls
            .iter()
            .any(|c| c.0 == "PATCH" && c.1.starts_with("/repos/acme/tools/pulls/1"))
    );

    // maxOpenContributions: 1 refuses a second run against the same target while it is open.
    let (st, v) = f.create(json!([{ "url": "https://github.com/acme/tools" }])).await;
    assert_eq!(st, 422);
    assert!(diag(&v).contains("maxOpenContributions"), "{v:#}");

    // The listed contributions.
    let (st, list) = get(&f.app, "/factories/default/contributions?state=open").await;
    assert_eq!(st, 200);
    assert_matches_schema("ContributionList", &list);
    assert_eq!(list["contributions"].as_array().unwrap().len(), 1);
    let cid = list["contributions"][0]["id"].as_str().unwrap().to_string();
    let (st, one) = get(&f.app, &format!("/factories/default/contributions/{cid}")).await;
    assert_eq!(st, 200, "{one:#}");
    assert_matches_schema("Contribution", &one);
    assert_eq!(one["run"]["id"], id);

    // A merged pull request, seen by polling, moves it to merged and deletes the branch.
    {
        let mut g = f.hub.lock().unwrap();
        g.pulls[0].3 = "closed".into();
        g.pulls[0].4 = true;
    }
    {
        let db = f.state.db();
        db.conn_ref()
            .execute("UPDATE contributions SET checked_at = 0", [])
            .unwrap();
    }
    forge_core::contrib::sweep(&f.state).await;
    let (_, one) = get(&f.app, &format!("/factories/default/contributions/{cid}")).await;
    assert_eq!(one["state"], "merged", "{one:#}");
    assert_eq!(one["branchDeleted"], true);
    assert_eq!(f.hub.lock().unwrap().deleted, [format!("acme/tools:{branch}")]);
    // Now a new run may target it again.
    let (st, _) = f.create(json!([{ "url": "https://github.com/acme/tools" }])).await;
    assert_eq!(st, 201);
}

#[tokio::test]
async fn a_repository_the_app_cannot_write_is_forked() {
    let Some(key) = app_key() else { return };
    let f = Forge::new(Some(key)).await;
    // The app is installed for acme and for the fork namespace, not for `other`.
    f.hub.lock().unwrap().installed.push("forge-bot".into());
    f.put_github(json!({ "forkNamespace": "forge-bot" })).await;
    let (st, run) = f.create(json!([{ "url": "https://github.com/other/lib" }])).await;
    assert_eq!(st, 201, "{run:#}");
    let id = run["id"].as_str().unwrap().to_string();
    let s = f.until_stage("implement").await;
    let lib = s["gitCredentials"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "lib")
        .unwrap()
        .clone();
    assert_eq!(lib["push"]["mode"], "fork");
    assert_eq!(lib["push"]["owner"], "forge-bot");
    assert_eq!(lib["push"]["token"], "ghs_lib_write");
    assert!(
        f.hub
            .lock()
            .unwrap()
            .forks
            .iter()
            .any(|x| x == "forge-bot/lib from other/lib")
    );
    let branch = format!("forge/{id}");
    f.submit(
        &s,
        json!({ "result": { "outputs": "Done." },
                "pushed": [{ "host": "github.com", "owner": "other", "name": "lib", "branch": branch, "headCommit": "def456" }] }),
    )
    .await;
    let h = f.until_stage("handoff").await;
    f.submit(&h, json!({ "result": { "outputs": "Add retries\n\nMore." } }))
        .await;
    let calls = f.hub.lock().unwrap().calls.clone();
    let open = calls
        .iter()
        .find(|c| c.0 == "POST" && c.1.starts_with("/repos/other/lib/pulls?"))
        .expect("a pull request from the fork");
    assert_eq!(open.2["head"], format!("forge-bot:{branch}"));
    // The title comes from the first line of the outputs, and the bot user's token opens it.
    assert_eq!(open.2["title"], "Add retries");
    assert_eq!(open.3, "Bearer ghp_bot_user_token");
    let r = f.run(&id).await;
    let c = r["contributions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["repository"]["name"] == "lib")
        .unwrap()
        .clone();
    assert_eq!(c["mode"], "fork");
    assert_eq!(c["head"]["owner"], "forge-bot");
    assert_eq!(c["state"], "open");
}

#[tokio::test]
async fn a_host_without_a_credential_fails_a_contributing_session() {
    let f = Forge::new(None).await;
    let (st, run) = f.create(json!([])).await;
    assert_eq!(st, 201, "{run:#}");
    // The implement session cannot get a write credential: the claim fails the attempt.
    for _ in 0..8 {
        if let Some(s) = f.claim().await {
            let next = s["packet"]["edges"][0]["stage"].as_str().unwrap_or("end").to_string();
            f.submit(&s, json!({ "result": { "next": next, "outputs": "ok" } }))
                .await;
        }
    }
    let r = f.run(run["id"].as_str().unwrap()).await;
    assert_eq!(r["status"], "failed", "{r:#}");
    assert!(r["reason"].as_str().unwrap().contains("has no credential"), "{r:#}");
}

#[tokio::test]
async fn a_project_can_opt_out() {
    let Some(key) = app_key() else { return };
    let f = Forge::new(Some(key)).await;
    f.hub.lock().unwrap().opt_out.push("acme/tools".into());
    f.put_github(json!({})).await;
    let (_, run) = f.create(json!([{ "url": "https://github.com/acme/tools" }])).await;
    for _ in 0..8 {
        if let Some(s) = f.claim().await {
            let next = s["packet"]["edges"][0]["stage"].as_str().unwrap_or("end").to_string();
            f.submit(&s, json!({ "result": { "next": next, "outputs": "ok" } }))
                .await;
        }
    }
    let r = f.run(run["id"].as_str().unwrap()).await;
    assert_eq!(r["status"], "failed");
    assert!(r["reason"].as_str().unwrap().contains("opts out"), "{r:#}");
}

// ---- provider events -------------------------------------------------------------------------

#[tokio::test]
async fn a_merged_pull_request_event_moves_its_contribution() {
    let Some(key) = app_key() else { return };
    let f = Forge::new(Some(key)).await;
    f.put_github(json!({})).await;
    // The factory takes GitHub events.
    let fy = f._dir.path().join("factory.yaml");
    let text = std::fs::read_to_string(&fy).unwrap();
    std::fs::write(
        &fy,
        text.replacen(
            "x-forge:\n",
            "x-forge:\n  providers:\n    github:\n      secretName: HOOK\n",
            1,
        ),
    )
    .unwrap();
    let (_, run) = f.create(json!([{ "url": "https://github.com/acme/tools" }])).await;
    let id = run["id"].as_str().unwrap().to_string();
    let s = f.until_stage("implement").await;
    let branch = format!("forge/{id}");
    f.submit(
        &s,
        json!({ "result": { "outputs": "x" },
                "pushed": [{ "host": "github.com", "owner": "acme", "name": "tools", "branch": branch, "headCommit": "aaa" }] }),
    )
    .await;
    let h = f.until_stage("handoff").await;
    f.submit(&h, json!({ "result": { "outputs": "PR" } })).await;
    // The secret for the webhook is read by name; this test's source does not set HOOK, so use
    // the engine's function directly.
    let payload = json!({
        "action": "closed",
        "repository": { "html_url": "https://github.com/acme/tools", "full_name": "acme/tools" },
        "pull_request": { "number": 1, "merged": true },
    });
    let detail = forge_core::contrib::on_github_event(&f.state, "pull_request.closed", &payload)
        .await
        .expect("the event names a contribution");
    assert!(detail.contains("merged"), "{detail}");
    let r = f.run(&id).await;
    let c = r["contributions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["repository"]["name"] == "tools")
        .unwrap()
        .clone();
    assert_eq!(c["state"], "merged");
    assert_eq!(c["branchDeleted"], true);
    // An event for a pull request Forge did not open names nothing.
    let other = json!({ "action": "closed", "repository": { "html_url": "https://github.com/acme/tools" },
                        "pull_request": { "number": 99, "merged": true } });
    assert!(
        forge_core::contrib::on_github_event(&f.state, "pull_request.closed", &other)
            .await
            .is_none()
    );
}
