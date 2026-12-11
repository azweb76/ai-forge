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
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut child = Command::new(FORGE)
        .arg("serve")
        .env("FORGE_LISTEN", format!("127.0.0.1:{port}"))
        .env("FORGE_FACTORY", factory)
        .env("FORGE_DB", db)
        .env_remove("FORGE_API")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
    let mut token = None;
    while let Some(Ok(line)) = lines.next() {
        if line.starts_with("forge_op_") {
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
        token: token.expect("first start prints an operator token"),
    }
}

fn forge(server: &Server, args: &[&str]) -> (i32, String, String) {
    let out = Command::new(FORGE)
        .args(args)
        .env("FORGE_API", &server.api)
        .env("FORGE_TOKEN", &server.token)
        .output()
        .unwrap();
    (
        out.status.code().unwrap(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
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
    assert!(out.contains("server phase 3"), "{out}");

    let (code, out, _) = forge(&server, &["inspect", "--json"]);
    assert_eq!(code, 0);
    let view: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(view["serverPhase"], 3);
}

#[test]
fn an_invalid_tree_exits_1_and_a_bad_token_exits_2() {
    let tmp = tempfile::tempdir().unwrap();
    let factory = tmp.path().join("factory");
    std::fs::create_dir_all(factory.join("workers")).unwrap();
    std::fs::write(
        factory.join("factory.yaml"),
        "schemaVersion: \"0.1\"\nname: x\nrepositories: []\n",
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
