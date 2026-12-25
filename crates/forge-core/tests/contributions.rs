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

const FACTORY: &str = r#"schemaVersion: "0.2.0"
name: Contributions
codeForges: [github]
repositories:
  - owner: acme
    name: widgets
workerDefaults:
  harness:
    type: claude-code
    model: sonnet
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
      to: end
"#;

fn write_factory(dir: &Path) {
    std::fs::write(dir.join("factory.yaml"), FACTORY).unwrap();
    for (w, front) in [
        ("foreman", "description: Drives the run.\nworkerRole: foreman\n"),
        (
            "implementer",
            "description: Writes the change.\nworkerRole: implement\n",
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
        Self::with_login(key, false, false).await
    }

    async fn with_login(key: Option<String>, local_login: bool, built_in: bool) -> Forge {
        install_tls_provider();
        let dir = tempfile::tempdir().unwrap();
        write_factory(dir.path());
        let key = key.unwrap_or_default();
        let state = state_with(
            dir.path(),
            Options {
                lease_seconds: 60,
                local_login,
                local_runner_hash: built_in.then(|| forge_core::tokens::hash(RUNNER_TOKEN)),
                secrets: Arc::new(move |n: &str| match n {
                    "GITHUB_TOKEN" if local_login => Some(FAKE_LOGIN.into()),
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
async fn only_listed_repositories_can_be_targeted() {
    let f = Forge::new(None).await;
    for target in [
        json!({"url": "https://github.com/acme/tools"}),
        json!({"host": "gitlab.com", "owner": "acme", "name": "widgets"}),
        json!({"owner": "acme", "name": "tools"}),
    ] {
        let (status, problem) = f.create(json!([target])).await;
        assert_eq!(status, 422, "{problem}");
        assert!(diag(&problem).contains("not in factory.yaml repositories"), "{problem}");
    }
    let (status, run) = f.create(json!([{"url": "https://github.com/acme/widgets"}])).await;
    assert_eq!(status, 201, "{run}");
    assert_eq!(run["repositories"].as_array().unwrap().len(), 1);
    assert_eq!(run["repositories"][0]["policy"], "listed");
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
async fn the_repository_picker_separates_the_saved_list_from_discovery() {
    let f = Forge::new(None).await;
    let (status, body) = get(&f.app, "/factories/default/repository-search").await;
    assert_eq!(status, 200, "{body}");
    assert_matches_schema("RepositorySearch", &body);
    assert_eq!(body["repositories"].as_array().unwrap().len(), 1);
    assert_eq!(body["repositories"][0]["name"], "widgets");
    assert_eq!(body["repositories"][0]["allowed"], true);

    let (status, body) = send_as(
        &f.app, TOKEN, "PUT", "/code-hosts/github.com",
        json!({"kind": "github", "apiUrl": f.api, "auth": {"token": {"secretName": "BOT_TOKEN"}}}),
    ).await;
    assert_eq!(status, 201, "{body}");
    let (status, body) = get(&f.app, "/factories/default/repository-search?discover=true&q=tool").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["credential"], "token");
    let tools = body["repositories"].as_array().unwrap().iter().find(|r| r["name"] == "tools").unwrap();
    assert_eq!(tools["allowed"], false);
    assert!(tools["reason"].as_str().unwrap().contains("not in factory.yaml repositories"));
    let (_, body) = get(&f.app, "/factories/default/repository-search?q=tool").await;
    assert_eq!(body["repositories"], json!([]));
}

#[tokio::test]
async fn the_repository_picker_lists_an_apps_installations() {
    let Some(key) = app_key() else {
        eprintln!("openssl is not installed; skipping");
        return;
    };
    let f = Forge::new(Some(key)).await;
    f.put_github(json!({})).await;
    let (st, v) = get(&f.app, "/factories/default/repository-search?discover=true").await;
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

const FAKE_LOGIN: &str = "fixture-local-login";

#[tokio::test]
async fn local_login_is_only_in_the_built_in_runners_read_credential() {
    for built_in in [true, false] {
        let f = Forge::with_login(None, true, built_in).await;
        let (st, _) = f
            .create(json!([{ "url": "https://github.com/acme/secrets-private" }]))
            .await;
        assert_eq!(st, 422);
        let (st, run) = f.create(json!([{ "url": "https://github.com/acme/tools" }])).await;
        assert_eq!(st, 201);
        let mut session = f.claim().await.unwrap();
        if built_in {
            let creds = session["gitCredentials"].as_array_mut().unwrap();
            assert_eq!(creds.len(), 2);
            for c in creds {
                assert_eq!(c["host"], "github.com");
                assert!(c.get("push").is_none());
                assert_eq!(c["read"]["method"], "localLogin");
                assert_eq!(c["read"]["username"], "x-access-token");
                assert!(c["read"]["token"].take() == FAKE_LOGIN);
            }
        } else {
            assert!(session.get("gitCredentials").is_none());
        }
        // Includes prompt, packet, agent secrets and clone URLs.
        assert!(!session.to_string().contains(FAKE_LOGIN));
        assert!(
            !f.run(run["id"].as_str().unwrap())
                .await
                .to_string()
                .contains(FAKE_LOGIN)
        );
        let db = f.state.db();
        let stored: bool = db.conn_ref().query_row(
            "SELECT EXISTS(SELECT 1 FROM sessions WHERE instr(packet, ?1) OR instr(secrets, ?1) OR instr(error, ?1))
             OR EXISTS(SELECT 1 FROM session_logs WHERE instr(chunk, ?1))
             OR EXISTS(SELECT 1 FROM code_hosts) OR EXISTS(SELECT 1 FROM contributions)",
            [FAKE_LOGIN], |r| r.get(0)
        ).unwrap();
        assert!(!stored);
    }
}

#[tokio::test]
async fn local_login_never_authorizes_delivery_or_other_hosts() {
    use forge_core::contrib::session_credentials;
    let f = Forge::with_login(None, true, true).await;
    let mut packet = json!({"repositories": [{
        "host":"github.com", "owner":"acme", "name":"tools", "path":"repos/acme/tools"
    }]});
    for mode in ["managed", "agent"] {
        packet["contribute"] = json!({"mode":mode,"branch":"forge/test"});
        let err = session_credentials(&f.state, "test", "default", &packet, true)
            .await
            .err()
            .unwrap();
        assert!(err.contains("has no credential") && !err.contains(FAKE_LOGIN));
    }
    packet.as_object_mut().unwrap().remove("contribute");
    for host in ["github.com.example.org", "gitlab.com", "github.com"] {
        let spec = serde_json::from_value(json!({"kind":"github"})).unwrap();
        forge_core::hosts::put(f.state.db().conn_ref(), host, &spec, 0).unwrap();
        packet["repositories"][0]["host"] = json!(host);
        if host == "github.com" {
            packet["repositories"][0]["cloneUrl"] = json!("https://mirror.example.org/acme/tools.git");
        }
        let git = session_credentials(&f.state, "test", "default", &packet, true)
            .await
            .unwrap();
        assert!(git.credentials.is_empty() && git.secrets.is_empty());
    }
    assert!(f.hub.lock().unwrap().calls.is_empty());
}

#[tokio::test]
async fn explicit_token_wins_and_missing_explicit_secret_fails_closed() {
    let f = Forge::with_login(None, true, true).await;
    for name in ["BOT_TOKEN", "MISSING"] {
        f.put_github(json!({"auth":{"token":{"secretName":name}}, "cloneUrl":null}))
            .await;
        let packet =
            json!({"repositories":[{"host":"github.com","owner":"acme","name":"tools","path":"repos/acme/tools"}]});
        let result = forge_core::contrib::session_credentials(&f.state, "test", "default", &packet, true).await;
        if name == "MISSING" {
            assert!(result.err().unwrap().contains("MISSING"));
        } else {
            let git = result.unwrap();
            assert!(git.credentials[0]["read"]["token"] == "ghp_bot_user_token");
            assert!(!json!(git.credentials).to_string().contains(FAKE_LOGIN));
        }
    }
}

#[tokio::test]
async fn unresolved_github_app_does_not_fall_back_to_local_login() {
    let f = Forge::with_login(None, true, true).await;
    let spec = serde_json::from_value(json!({
        "kind": "github",
        "apiUrl": f.api,
        "auth": {"githubApp": {"appId": 42, "privateKeySecretName": "MISSING_APP_KEY"}}
    }))
    .unwrap();
    forge_core::hosts::put(f.state.db().conn_ref(), "github.com", &spec, 0).unwrap();
    let (status, run) = f.create(json!([{ "url": "https://github.com/acme/tools" }])).await;
    assert_eq!(status, 201);
    assert!(f.claim().await.is_none());
    let (failed, leaked): (bool, bool) = f
        .state
        .db()
        .conn_ref()
        .query_row(
            "SELECT instr(error, 'MISSING_APP_KEY') > 0, instr(error, ?2) > 0 FROM sessions WHERE run_id = ?1",
            [run["id"].as_str().unwrap(), FAKE_LOGIN],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert!(failed && !leaked);
    assert!(f.hub.lock().unwrap().calls.is_empty());
}
