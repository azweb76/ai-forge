//! The `forge` binary end to end: `serve` in one process, `validate` and `inspect` against it.

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const FORGE: &str = env!("CARGO_BIN_EXE_forge");

fn fixture(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../forge-core/tests/fixtures/valid")
        .join(name)
}

struct Server {
    child: Child,
    api: String,
    token: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn serve(factory: &Path, db: &Path) -> Server {
    serve_with(factory, db, &[])
}

fn serve_with(factory: &Path, db: &Path, env: &[(&str, &str)]) -> Server {
    serve_with_args(factory, db, env, &[])
}

fn serve_with_args(factory: &Path, db: &Path, env: &[(&str, &str)], args: &[&str]) -> Server {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut child = Command::new(FORGE)
        .arg("serve")
        .args(args)
        .env("FORGE_LOCAL_RUNNERS", "off")
        .env("FORGE_LISTEN", format!("127.0.0.1:{port}"))
        .env("FORGE_FACTORY", factory)
        .env("FORGE_DB", db)
        .env_remove("FORGE_API")
        .envs(env.iter().copied())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
    let mut token = None;
    while let Some(Ok(line)) = lines.next() {
        if line.starts_with("forge_op_") && token.is_none() {
            token = Some(line.trim().to_string());
        }
        if line.contains("listening on") {
            break;
        }
    }
    // Keep draining stderr so the server never blocks on a full pipe.
    std::thread::spawn(move || for _ in lines {});
    let api = format!("http://127.0.0.1:{port}");
    let deadline = Instant::now() + Duration::from_secs(10);
    while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(Instant::now() < deadline, "forge serve did not come up");
        std::thread::sleep(Duration::from_millis(50));
    }
    Server {
        child,
        api,
        token: if args.contains(&"--no-auth") {
            assert!(token.is_none(), "--no-auth minted a token on startup");
            String::new()
        } else {
            token.expect("first start prints an operator token")
        },
    }
}

fn forge(server: &Server, args: &[&str]) -> (i32, String, String) {
    forge_as(server, &server.token, args)
}

fn forge_as(server: &Server, token: &str, args: &[&str]) -> (i32, String, String) {
    let mut command = Command::new(FORGE);
    command
        .args(args)
        .env("FORGE_API", &server.api)
        .env_remove("FORGE_FACTORY_ID");
    if token.is_empty() {
        command.env_remove("FORGE_TOKEN");
    } else {
        command.env("FORGE_TOKEN", token);
    }
    let out = command.output().unwrap();
    (
        out.status.code().unwrap(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

#[test]
fn no_auth_works_with_the_cli_without_a_token() {
    let tmp = tempfile::tempdir().unwrap();
    let server = serve_with_args(&fixture("full"), &tmp.path().join("forge.sqlite"), &[], &["--no-auth"]);
    let (code, out, err) = forge(&server, &["factory", "list"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("default"), "{out}");
    let (code, _, err) = forge(&server, &["token", "list"]);
    assert_eq!(code, 0, "{err}");
}

#[test]
fn validate_and_inspect_call_the_api() {
    let tmp = tempfile::tempdir().unwrap();
    let server = serve(&fixture("full"), &tmp.path().join("forge.sqlite"));

    let (code, out, err) = forge(&server, &["validate"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("valid: 0 error(s), 0 warning(s), 1 note(s)"), "{out}");
    assert!(out.contains("gate-when"), "{out}");

    let (code, out, _) = forge(&server, &["validate", "--json"]);
    assert_eq!(code, 0);
    let report: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(report["valid"], true);

    let (code, out, err) = forge(&server, &["inspect"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("workers/implementer  (phase 2, active)"), "{out}");
    assert!(out.contains("runners/linux  (phase 3, active)"), "{out}");
    assert!(
        out.contains("server phase 12 (built: 1, 2, 3, 4, 5, 6, 7, 8, 10, 11, 12)"),
        "{out}"
    );

    let (code, out, _) = forge(&server, &["inspect", "--json"]);
    assert_eq!(code, 0);
    let view: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(view["serverPhase"], 12);
}

#[test]
fn an_invalid_tree_exits_1_and_a_bad_token_exits_2() {
    let tmp = tempfile::tempdir().unwrap();
    let factory = tmp.path().join("factory");
    std::fs::create_dir_all(factory.join("workers")).unwrap();
    std::fs::write(
        factory.join("factory.yaml"),
        "schemaVersion: \"0.2.0\"\nname: x\nrepositories: []\n",
    )
    .unwrap();
    let server = serve(&factory, &tmp.path().join("forge.sqlite"));

    let (code, out, _) = forge(&server, &["validate"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("factory.yaml"), "{out}");
    assert!(out.contains("invalid:"), "{out}");

    let out = Command::new(FORGE)
        .args(["validate"])
        .env("FORGE_API", &server.api)
        .env("FORGE_TOKEN", "forge_op_wrong")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(err.contains("401"), "{err}");
    assert!(!err.contains("forge_op_wrong"), "the token must not be echoed: {err}");
}

#[test]
fn an_unreachable_server_exits_2() {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let out = Command::new(FORGE)
        .args(["inspect"])
        .env("FORGE_API", format!("http://127.0.0.1:{port}"))
        .env("FORGE_TOKEN", "x")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("Is `forge serve` running?")
    );
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn factories_are_added_and_picked_from_the_cli() {
    let tmp = tempfile::tempdir().unwrap();
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/spec-driven");
    let (a, b) = (tmp.path().join("a"), tmp.path().join("payments"));
    copy_tree(&example, &a);
    copy_tree(&example, &b);
    let server = serve_with(
        &a,
        &tmp.path().join("forge.sqlite"),
        &[("FORGE_EXECUTORS", r#"{"claude-code": ["claude", "{result}"]}"#)],
    );

    // One factory: commands need no --factory.
    let (code, out, err) = forge(&server, &["validate"]);
    assert_eq!(code, 0, "{out}{err}");

    let (code, out, err) = forge(&server, &["factory", "add", "payments", b.to_str().unwrap()]);
    assert_eq!(code, 0, "{err}");
    assert!(out.starts_with("payments"), "{out}");
    let (code, out, _) = forge(&server, &["factory", "list"]);
    assert_eq!(code, 0);
    assert!(out.contains("default") && out.contains("payments"), "{out}");

    // Two factories: the CLI names them and exits 2 until one is picked.
    let (code, _, err) = forge(&server, &["run", "list"]);
    assert_eq!(code, 2);
    assert!(err.contains("default, payments"), "{err}");
    let (code, out, err) = forge(
        &server,
        &["run", "start", "--factory", "payments", "add a flag", "--json"],
    );
    assert_eq!(code, 0, "{out}{err}");
    let run: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(run["factory"], "payments");
    let (code, out, _) = forge(&server, &["run", "list", "--factory", "default"]);
    assert_eq!(code, 0);
    assert!(out.trim().is_empty(), "{out}");

    // An operator token for payments uses it without --factory, and cannot reach default.
    let (code, token, err) = forge(&server, &["token", "create", "--factory", "payments"]);
    assert_eq!(code, 0, "{err}");
    let token = token.trim().to_string();
    let (code, out, err) = forge_as(&server, &token, &["run", "list"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains(run["id"].as_str().unwrap()), "{out}");
    let (code, _, err) = forge_as(&server, &token, &["run", "list", "--factory", "default"]);
    assert_eq!(code, 2);
    assert!(err.contains("404"), "{err}");
    let (code, _, err) = forge_as(&server, &token, &["factory", "add", "x", tmp.path().to_str().unwrap()]);
    assert_eq!(code, 2);
    assert!(err.contains("admin token"), "{err}");

    let (code, out, _) = forge(&server, &["token", "list"]);
    assert_eq!(code, 0);
    assert_eq!(out.lines().count(), 2, "{out}");
}
