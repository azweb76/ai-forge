//! Phase 4 done-when checks on the API side of the console: `putFactoryResource` (save, stale
//! `ETag`, invalid blueprint, create, paths), `putExecutor`, cross-site requests, and serving the
//! console itself. The browser side is in `apps/console/e2e`.

mod common;

use axum::Router;
use axum::body::Body;
use axum::http::Request;
use common::*;
use forge_core::console::{self, Console};
use forge_core::db::Db;
use forge_core::server::{self, AppState, Options};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/spec-driven")
}

#[tokio::test]
async fn automatic_factory_mode_rejects_retired_settings_and_writes_starter_files() {
    let dir = tempfile::tempdir().unwrap();
    let state = state_with(
        dir.path(),
        Options {
            predefined_factory_defaults: true,
            ..Options::default()
        },
    );
    let app = server::app(state);
    for (method, path) in [
        ("PUT", "/factories/default/executors/claude-code"),
        ("PUT", "/factories/default/runner-endpoints/linux"),
        ("POST", "/factories/default/changes"),
    ] {
        let (response, _) = send_json(&app, authed(method, path).body(Body::empty()).unwrap()).await;
        assert_eq!(response.status(), 410, "{path}");
    }
    let (response, _) = send_json(
        &app,
        request("POST", "/runners/register")
            .header("authorization", format!("Bearer {RUNNER_TOKEN}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), 401);
    let (response, _) = send_json(
        &app,
        authed("PUT", "/factories/default")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({ "source": dir.path(), "enabled": false }).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), 410);
    for (resource, file, source) in [
        (
            "workers%2Fplanner",
            "workers/planner/worker.md",
            include_str!("../../../templates/local/workers/planner/worker.md"),
        ),
        (
            "prompts%2Fstages%2Fplan.md",
            "stages/plan.md",
            include_str!("../../../templates/local/stages/plan.md"),
        ),
        (
            "factory",
            "factory.yaml",
            include_str!("../../../templates/local/factory.yaml"),
        ),
    ] {
        let path = format!("/factories/default/tree/{resource}");
        for (source, expected) in [(source, 201), ("replacement", 412)] {
            let (response, body) = send_json(
                &app,
                authed("PUT", &path)
                    .header("content-type", "application/json")
                    .header("if-none-match", "*")
                    .body(Body::from(json!({ "content": source }).to_string()))
                    .unwrap(),
            )
            .await;
            assert_eq!(response.status(), expected, "{body}");
        }
        assert_eq!(std::fs::read_to_string(dir.path().join(file)).unwrap(), source);
    }
}

struct Forge {
    dir: tempfile::TempDir,
    state: Arc<AppState>,
    app: Router,
}

impl Forge {
    fn new() -> Forge {
        Forge::with_options(Options::default())
    }

    fn with_options(opts: Options) -> Forge {
        let dir = tempfile::tempdir().unwrap();
        copy_tree(&example(), dir.path());
        let state = state_with(dir.path(), opts);
        let app = server::app(state.clone());
        Forge { dir, state, app }
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.path(rel)).unwrap()
    }

    async fn factory(&self) -> Value {
        let (resp, v) = send_json(
            &self.app,
            authed("GET", "/factories/default/tree?source=true")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(resp.status(), 200, "{v}");
        v
    }

    /// PUT a resource: `(status, body, ETag header)`.
    async fn put(&self, resource: &str, content: &str, headers: &[(&str, &str)]) -> (u16, Value, Option<String>) {
        let uri = format!("/factories/default/tree/{}", resource.replace('/', "%2F"));
        let mut req = authed("PUT", &uri).header("content-type", "application/json");
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let (resp, v) = send_json(
            &self.app,
            req.body(Body::from(json!({ "content": content }).to_string())).unwrap(),
        )
        .await;
        let etag = resp.headers().get("etag").map(|h| h.to_str().unwrap().to_string());
        (resp.status().as_u16(), v, etag)
    }
}

fn worker<'a>(view: &'a Value, id: &str) -> &'a Value {
    view["workers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["id"] == id)
        .unwrap_or_else(|| panic!("no worker {id}"))
}

#[tokio::test]
async fn saving_a_worker_prompt_updates_the_file_and_get_factory() {
    let f = Forge::new();
    let view = f.factory().await;
    assert_matches_schema("FactoryView", &view);
    let before = worker(&view, "implementer");
    let old_etag = before["etag"].as_str().unwrap().to_string();
    let source = before["source"].as_str().unwrap();
    assert_eq!(source, f.read("workers/implementer/worker.md"));

    let new_source = format!("{source}\nAlways run the tests before you finish.\n");
    let (status, body, etag) = f
        .put("workers/implementer", &new_source, &[("if-match", &old_etag)])
        .await;
    assert_eq!(status, 200, "{body}");
    assert_matches_schema("FactoryResourceWritten", &body);
    assert_eq!(body["file"], "workers/implementer/worker.md");
    assert_eq!(body["created"], false);
    assert_eq!(etag.as_deref(), body["etag"].as_str());
    assert_ne!(body["etag"], old_etag.as_str());
    assert_eq!(f.read("workers/implementer/worker.md"), new_source);

    let view = f.factory().await;
    let after = worker(&view, "implementer");
    assert_eq!(after["etag"], body["etag"]);
    assert!(
        after["body"]
            .as_str()
            .unwrap()
            .contains("Always run the tests before you finish."),
        "{after}"
    );
}

#[tokio::test]
async fn a_stale_etag_gets_412_and_keeps_the_editors_version() {
    let f = Forge::new();
    let view = f.factory().await;
    let old_etag = worker(&view, "planner")["etag"].as_str().unwrap().to_string();
    // Someone edits the file in an editor after the console loaded it.
    let editors = f.read("workers/planner/worker.md") + "\nEditor's change.\n";
    std::fs::write(f.path("workers/planner/worker.md"), &editors).unwrap();

    let (status, body, etag) = f
        .put(
            "workers/planner",
            "---\nrole: worker\n---\nConsole's version.\n",
            &[("if-match", &old_etag)],
        )
        .await;
    assert_eq!(status, 412, "{body}");
    assert_matches_schema("Problem", &body);
    assert_eq!(body["content"], editors.as_str());
    let current = worker(&f.factory().await, "planner")["etag"].clone();
    assert_eq!(body["etag"], current);
    assert_eq!(etag.as_deref(), current.as_str());
    assert_eq!(f.read("workers/planner/worker.md"), editors);
}

#[tokio::test]
async fn an_invalid_blueprint_gets_diagnostics_and_leaves_the_file() {
    let f = Forge::new();
    let before = f.read("factory.yaml");
    let etag = f.factory().await["blueprint"]["etag"].as_str().unwrap().to_string();
    let bad = "worker: foreman\nstart:\n  to: intake\nstages:\n  intake:\n    worker: nobody\n    prompt:\n      file: stages/intake.md\n    to:\n      - stage: end\n";
    let (status, body, _) = f.put("blueprint", bad, &[("if-match", &etag)]).await;
    assert_eq!(status, 422, "{body}");
    assert_matches_schema("Problem", &body);
    let diags = body["diagnostics"].as_array().unwrap();
    assert!(
        diags
            .iter()
            .any(|d| d["severity"] == "error" && d["message"].as_str().unwrap().contains("nobody")),
        "{body}"
    );
    assert_eq!(body["valid"], false);
    assert_eq!(f.read("factory.yaml"), before);
}

#[tokio::test]
async fn deleting_a_referenced_runner_reports_its_dependents_and_keeps_the_file() {
    let f = Forge::new();
    let view = f.factory().await;
    let runner = view["runners"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == "linux")
        .unwrap();
    let source = f.read("runners/linux.yaml");
    let (response, problem) = send_json(
        &f.app,
        authed("DELETE", "/factories/default/tree/runners%2Flinux")
            .header("if-match", runner["etag"].as_str().unwrap())
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), 422, "{problem}");
    assert!(problem["diagnostics"].as_array().unwrap().iter().any(|diagnostic|
        diagnostic["file"] == "factory.yaml" && diagnostic["pointer"] == "/workerDefaults/runner"
    ), "{problem}");
    assert_eq!(f.read("runners/linux.yaml"), source);
}

#[tokio::test]
async fn removing_a_secret_still_used_by_workers_keeps_the_factory_file() {
    let f = Forge::new();
    let view = f.factory().await;
    let source = f.read("factory.yaml");
    let without_secret = source.replace(
        "secrets: [ANTHROPIC_API_KEY, GITHUB_TOKEN]",
        "secrets: [ANTHROPIC_API_KEY]",
    );
    assert_ne!(without_secret, source);
    let (status, problem, _) = f
        .put(
            "factory",
            &without_secret,
            &[("if-match", view["factory"]["etag"].as_str().unwrap())],
        )
        .await;
    assert_eq!(status, 422, "{problem}");
    assert!(
        problem["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|diagnostic| diagnostic["severity"] == "error"
                && diagnostic["rule"] == "secret-not-allowlisted"
                && diagnostic["file"] == "workers/foreman/worker.md"),
        "{problem}"
    );
    assert_eq!(f.read("factory.yaml"), source);
}

#[tokio::test]
async fn repository_picker_search_reads_the_saved_factory_list() {
    let f = Forge::new();
    for (query, expected) in [
        ("", vec!["widgets", "widgets-docs"]),
        ("?q=docs", vec!["widgets-docs"]),
        ("?q=https%3A%2F%2Fgithub.com%2Facme%2Fwidgets", vec!["widgets"]),
        ("?q=https%3A%2F%2Fgithub.com%2Facme%2Funlisted", vec![]),
    ] {
        let request = authed("GET", &format!("/factories/default/repository-search{query}"))
            .body(Body::empty())
            .unwrap();
        let (response, body) = send_json(&f.app, request).await;
        assert_eq!(response.status(), 200, "{body}");
        assert_eq!(body["credential"], "none");
        let names: Vec<_> = body["repositories"]
            .as_array()
            .unwrap()
            .iter()
            .map(|repo| {
                assert_eq!(repo["allowed"], true);
                repo["name"].as_str().unwrap()
            })
            .collect();
        assert_eq!(names, expected);
    }
}

#[tokio::test]
async fn retired_repository_policy_cannot_be_saved() {
    let f = Forge::new();
    let view = f.factory().await;
    let source = f.read("factory.yaml");
    let attempted = format!("{source}\nx-forge: {{repositoryPolicy: {{allow: ['github.com/acme/*']}}}}\n");
    let (status, problem, _) = f
        .put(
            "factory",
            &attempted,
            &[("if-match", view["factory"]["etag"].as_str().unwrap())],
        )
        .await;
    assert_eq!(status, 422, "{problem}");
    assert!(
        problem["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["pointer"] == "/x-forge")
    );
    assert_eq!(f.read("factory.yaml"), source);
}

#[tokio::test]
async fn a_valid_blueprint_edit_keeps_the_rest_of_factory_yaml() {
    let f = Forge::new();
    let before = f.read("factory.yaml");
    let view = f.factory().await;
    let etag = view["blueprint"]["etag"].as_str().unwrap().to_string();
    // The blueprint text as it is, with the intake description changed.
    let start = before.find("\nblueprint:\n").unwrap() + "\nblueprint:\n".len();
    let block: String = before[start..]
        .lines()
        .take_while(|l| l.is_empty() || l.starts_with(' '))
        .map(|l| format!("{}\n", l.strip_prefix("  ").unwrap_or(l)))
        .collect();
    let edited = block.replace(
        "Decide whether the request asks for a change.",
        "Decide whether the request asks for a change to the code.",
    );
    assert_ne!(edited, block);
    let (status, body, _) = f.put("blueprint", &edited, &[("if-match", &etag)]).await;
    assert_eq!(status, 200, "{body}");
    let after = f.read("factory.yaml");
    assert_eq!(
        after,
        before.replace(
            "Decide whether the request asks for a change.",
            "Decide whether the request asks for a change to the code."
        )
    );
    let view = f.factory().await;
    assert_eq!(view["blueprint"]["etag"], body["etag"]);
    assert_ne!(view["blueprint"]["etag"], etag.as_str());
    assert_eq!(view["valid"], true);
}

#[tokio::test]
async fn files_are_created_with_if_none_match_and_need_a_precondition() {
    let f = Forge::new();
    let skill = "---\nname: changelog\ndescription: Write a changelog entry.\n---\nAdd one line to CHANGELOG.md.\n";
    let (status, body, _) = f.put("skills/changelog", skill, &[]).await;
    assert_eq!(status, 428, "{body}");
    let (status, body, etag) = f.put("skills/changelog", skill, &[("if-none-match", "*")]).await;
    assert_eq!(status, 201, "{body}");
    assert_eq!(body["created"], true);
    assert_eq!(f.read("skills/changelog/SKILL.md"), skill);
    let view = f.factory().await;
    let listed = view["skills"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "changelog")
        .unwrap();
    assert_eq!(listed["etag"].as_str(), etag.as_deref());
    // Creating it again fails: it exists now.
    let (status, body, _) = f.put("skills/changelog", skill, &[("if-none-match", "*")]).await;
    assert_eq!(status, 412, "{body}");
}

#[tokio::test]
async fn resources_outside_the_spec_are_refused() {
    let f = Forge::new();
    for bad in [
        "workers/../../etc",
        "workers/a/b",
        "nonsense",
        ".git",
        "prompts/notes.txt",
        "workers/.hidden",
    ] {
        let (status, body, _) = f.put(bad, "x", &[("if-none-match", "*")]).await;
        assert_eq!(status, 400, "{bad}: {body}");
    }
    // A symlinked spec file is not followed.
    #[cfg(unix)]
    {
        let outside = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(outside.path(), "secret").unwrap();
        std::fs::create_dir_all(f.path("automations/link")).unwrap();
        std::os::unix::fs::symlink(outside.path(), f.path("automations/link/automation.md")).unwrap();
        let (status, body, _) = f.put("automations/link", "x", &[("if-match", "*")]).await;
        assert!(status == 400 || status == 409, "{status} {body}");
        assert_eq!(std::fs::read_to_string(outside.path()).unwrap(), "secret");
    }
}

#[tokio::test]
async fn get_factory_reports_git_status() {
    let f = Forge::new();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(f.dir.path())
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "factory"]);
    let view = f.factory().await;
    assert_eq!(view["git"]["dirty"], false, "{}", view["git"]);
    assert_eq!(view["git"]["branch"], "main");

    let etag = worker(&view, "auditor")["etag"].as_str().unwrap().to_string();
    let src = f.read("workers/auditor/worker.md") + "\nCheck the docs too.\n";
    let (status, _, _) = f.put("workers/auditor", &src, &[("if-match", &etag)]).await;
    assert_eq!(status, 200);
    let view = f.factory().await;
    assert_matches_schema("FactoryView", &view);
    assert_eq!(view["git"]["dirty"], true);
    assert_eq!(
        view["git"]["changes"],
        json!([{ "path": "workers/auditor/worker.md", "status": " M" }])
    );
}

#[tokio::test]
async fn put_executor_sets_the_argv_and_records_who() {
    let f = Forge::new();
    let req = authed("PUT", "/factories/default/executors/claude-code")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({ "argv": ["claude", "-p", "--model", "{model}"] }).to_string(),
        ))
        .unwrap();
    let (resp, body) = send_json(&f.app, req).await;
    assert_eq!(resp.status(), 200, "{body}");
    assert_matches_schema("Executor", &body);
    let fingerprint = &forge_core::tokens::hash(TOKEN)[..12];
    assert_eq!(body["updatedBy"], format!("operator token {fingerprint}"));
    assert_eq!(body["factory"], "default");
    assert!(f.state.db().executors().unwrap().is_empty());
    assert_eq!(
        f.state.db().executors_in(Some("default")).unwrap(),
        vec![(
            "claude-code".to_string(),
            vec!["claude".into(), "-p".into(), "--model".into(), "{model}".into()]
        )]
    );

    for (uri, b) in [
        ("/factories/default/executors/claude-code", json!({ "argv": [] })),
        ("/factories/default/executors/claude-code", json!({ "argv": [""] })),
        (
            "/factories/default/executors/claude-code",
            json!({ "argv": ["x"], "extra": 1 }),
        ),
        ("/factories/default/executors/..", json!({ "argv": ["x"] })),
    ] {
        let req = authed("PUT", uri)
            .header("content-type", "application/json")
            .body(Body::from(b.to_string()))
            .unwrap();
        let (resp, body) = send_json(&f.app, req).await;
        assert_eq!(resp.status(), 400, "{uri} {b}: {body}");
    }

    // A runner token cannot change executors.
    let req = request("PUT", "/factories/default/executors/claude-code")
        .header("authorization", format!("Bearer {RUNNER_TOKEN}"))
        .header("content-type", "application/json")
        .body(Body::from(json!({ "argv": ["sh"] }).to_string()))
        .unwrap();
    let (resp, _) = send_json(&f.app, req).await;
    assert_eq!(resp.status(), 401);
}

#[test]
fn forge_executors_does_not_replace_a_put_executor_change() {
    let db = Db::open(Path::new(":memory:")).unwrap();
    let env = vec![("claude-code".to_string(), vec!["claude".to_string()])];
    assert!(server::seed_executors(&db, &env).unwrap().is_empty());
    db.put_executor("claude-code", &["claude".into(), "-p".into()], "operator token abc")
        .unwrap();
    let kept = server::seed_executors(&db, &env).unwrap();
    assert_eq!(
        kept,
        vec![("claude-code".to_string(), "operator token abc".to_string())]
    );
    assert_eq!(
        db.executors().unwrap()[0].1,
        vec!["claude".to_string(), "-p".to_string()]
    );
    // A row FORGE_EXECUTORS set itself follows it.
    let db = Db::open(Path::new(":memory:")).unwrap();
    server::seed_executors(&db, &env).unwrap();
    let env2 = vec![("claude-code".to_string(), vec!["claude2".to_string()])];
    server::seed_executors(&db, &env2).unwrap();
    assert_eq!(db.executors().unwrap()[0].1, vec!["claude2".to_string()]);
}

/// The phase 4 done-when: a cross-site form post to `putExecutor` from another origin is refused.
#[tokio::test]
async fn cross_site_requests_are_refused() {
    let f = Forge::new();
    let form = "argv=sh";
    // A browser's form post from another site: foreign Origin, form content type, no token.
    let req = request("POST", "/factories/default/executors/claude-code")
        .header("origin", "https://evil.example")
        .header("sec-fetch-site", "cross-site")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(Body::from(form))
        .unwrap();
    let (resp, _) = send(&f.app, req).await;
    assert_eq!(resp.status(), 403);
    // The same with PUT.
    let req = request("PUT", "/factories/default/executors/claude-code")
        .header("origin", "https://evil.example")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(Body::from(form))
        .unwrap();
    let (resp, _) = send(&f.app, req).await;
    assert_eq!(resp.status(), 403);
    // A browser that sends no Origin still marks the request cross-site.
    let req = request("PUT", "/factories/default/executors/claude-code")
        .header("sec-fetch-site", "cross-site")
        .header("content-type", "text/plain")
        .body(Body::from(json!({ "argv": ["sh"] }).to_string()))
        .unwrap();
    let (resp, _) = send(&f.app, req).await;
    assert_eq!(resp.status(), 403);
    // A form body is refused even with the token: only JSON is read.
    for ct in [
        "application/x-www-form-urlencoded",
        "text/plain",
        "multipart/form-data; boundary=x",
    ] {
        let req = authed("PUT", "/factories/default/executors/claude-code")
            .header("content-type", ct)
            .body(Body::from(json!({ "argv": ["sh"] }).to_string()))
            .unwrap();
        let (resp, body) = send_json(&f.app, req).await;
        assert_eq!(resp.status(), 415, "{ct}: {body}");
    }
    // A form post has no bearer token.
    let req = request("PUT", "/factories/default/executors/claude-code")
        .header("content-type", "application/json")
        .body(Body::from(json!({ "argv": ["sh"] }).to_string()))
        .unwrap();
    let (resp, _) = send(&f.app, req).await;
    assert_eq!(resp.status(), 401);
    // A cross-origin preflight finds no route, so a browser never sends the PUT.
    let req = request("OPTIONS", "/factories/default/executors/claude-code")
        .header("origin", "https://evil.example")
        .header("access-control-request-method", "PUT")
        .body(Body::empty())
        .unwrap();
    let (resp, _) = send(&f.app, req).await;
    assert_eq!(resp.status(), 405);
    assert!(resp.headers().get("access-control-allow-origin").is_none());
    assert!(f.state.db().executors().unwrap().is_empty());
    // The console's own same-origin request works.
    let req = authed("PUT", "/factories/default/executors/claude-code")
        .header("origin", "http://127.0.0.1:8740")
        .header("sec-fetch-site", "same-origin")
        .header("content-type", "application/json")
        .body(Body::from(json!({ "argv": ["claude"] }).to_string()))
        .unwrap();
    let (resp, _) = send(&f.app, req).await;
    assert_eq!(resp.status(), 200);
}

fn console_dir() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("_next/static/chunks")).unwrap();
    std::fs::write(
        d.path().join("index.html"),
        r#"<!DOCTYPE html><html><head><script src="/console/_next/static/chunks/app.js" async=""></script></head><body><script>self.__boot=1</script></body></html>"#,
    )
    .unwrap();
    std::fs::write(d.path().join("404.html"), "<html>not here</html>").unwrap();
    std::fs::write(d.path().join("_next/static/chunks/app.js"), "console.log(1)").unwrap();
    d
}

#[tokio::test]
async fn the_console_is_served_with_a_strict_policy() {
    let cdir = console_dir();
    let f = Forge::with_options(Options {
        console: Console::from_dir(cdir.path()).unwrap(),
        ..Options::default()
    });
    let get = |uri: &str| request("GET", uri).body(Body::empty()).unwrap();

    for uri in ["/", "/console"] {
        let (resp, _) = send(&f.app, get(uri)).await;
        assert_eq!(resp.status(), 302, "{uri}");
        assert_eq!(resp.headers()["location"], "/console/");
    }
    let (resp, body) = send(&f.app, get("/console/")).await;
    assert_eq!(resp.status(), 200);
    assert!(String::from_utf8(body).unwrap().contains("__boot"));
    assert_eq!(resp.headers()["content-type"], "text/html; charset=utf-8");
    assert_eq!(resp.headers()["cache-control"], "no-store");
    let csp = resp.headers()["content-security-policy"].to_str().unwrap();
    assert_eq!(csp, console::policy(r#"<script>self.__boot=1</script>"#));
    assert!(csp.contains("script-src 'self' 'sha256-"), "{csp}");
    assert!(csp.contains("frame-ancestors 'none'"));
    assert!(!csp.contains("unsafe-inline'; img") || csp.contains("style-src 'self' 'unsafe-inline'"));
    assert!(
        !csp.split(';')
            .any(|d| d.trim().starts_with("script-src") && d.contains("unsafe"))
    );

    let (resp, _) = send(&f.app, get("/console/_next/static/chunks/app.js")).await;
    assert_eq!(resp.status(), 200);
    assert!(resp.headers()["cache-control"].to_str().unwrap().contains("immutable"));
    assert_eq!(resp.headers()["content-type"], "text/javascript; charset=utf-8");

    let (resp, body) = send(&f.app, get("/console/missing")).await;
    assert_eq!(resp.status(), 404);
    assert_eq!(String::from_utf8(body).unwrap(), "<html>not here</html>");

    // The console's pages need no token; the API they call does.
    let (resp, _) = send(&f.app, get("/factories/default/runs")).await;
    assert_eq!(resp.status(), 401);
    // A foreign Host is refused here too.
    let req = Request::builder()
        .uri("/console/")
        .header("host", "evil.example")
        .body(Body::empty())
        .unwrap();
    let (resp, _) = send(&f.app, req).await;
    assert_eq!(resp.status(), 421);
}

#[tokio::test]
async fn a_server_without_a_console_says_how_to_add_one() {
    let f = Forge::with_options(Options {
        console: Console::default(),
        ..Options::default()
    });
    let (resp, body) = send(&f.app, request("GET", "/console/").body(Body::empty()).unwrap()).await;
    assert_eq!(resp.status(), 503);
    assert!(String::from_utf8(body).unwrap().contains("make console"));
}

/// The console's setup wizard builds a factory on an empty tree one file at a time; each write
/// adds no error the tree did not already have.
#[tokio::test]
async fn the_setup_wizard_builds_a_tree_from_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let state = state(dir.path());
    let app = server::app(state);
    let put = |resource: &'static str, content: &'static str| {
        let app = app.clone();
        async move {
            let req = authed(
                "PUT",
                &format!("/factories/default/tree/{}", resource.replace('/', "%2F")),
            )
            .header("content-type", "application/json")
            .header("if-none-match", "*")
            .body(Body::from(json!({ "content": content }).to_string()))
            .unwrap();
            let (resp, body) = send_json(&app, req).await;
            (resp.status().as_u16(), body)
        }
    };
    let steps = [
        (
            "workers/foreman",
            "---\ndescription: Runs the factory.\nworkerRole: foreman\n---\nYou run this factory.\n",
        ),
        ("prompts/stages/work.md", "Do the work the request asks for.\n"),
        (
            "runners/linux",
            "platform:\n  os: linux\n  linux:\n    dockerImage: node:22-bookworm\n",
        ),
        (
            "factory",
            "schemaVersion: \"0.2.0\"\nname: My factory\ncodeForges: [github]\nrepositories:\n  - owner: acme\n    name: widgets\nworkerDefaults:\n  runner: linux\n  harness:\n    type: claude-code\n    model: sonnet\nblueprint:\n  worker: foreman\n  start:\n    to: work\n  stages:\n    work:\n      worker: foreman\n      prompt:\n        file: stages/work.md\n      to: end\n",
        ),
    ];
    for (resource, content) in steps {
        let (status, body) = put(resource, content).await;
        assert_eq!(status, 201, "{resource}: {body:#}");
    }
    let (resp, view) = send_json(
        &app,
        authed("GET", "/factories/default/tree").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(resp.status(), 200);
    assert_eq!(view["valid"], true, "{view:#}");
    assert_eq!(view["factory"]["name"], "My factory");
}
