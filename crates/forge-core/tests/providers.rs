//! Phase 8 done-when checks on the server side: Slack, Linear and Jira events open runs through
//! `createRun`, each factory is its own OIDC issuer, and a claim carries the platform, the
//! capabilities and short-lived cloud identity tokens.

mod common;

use axum::Router;
use axum::body::Body;
use base64::Engine;
use common::*;
use forge_core::server::{self, AppState, Options};
use ring::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;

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

struct Forge {
    _dir: tempfile::TempDir,
    state: Arc<AppState>,
    app: Router,
    machine: String,
}

impl Forge {
    /// The example on the `host` runner, with the three automations. `integrations` and
    /// `cloud` are inserted into factory.yaml when given.
    async fn new(cloud: Option<&str>) -> Forge {
        let dir = tempfile::tempdir().unwrap();
        copy_tree(&example(), dir.path());
        let f = dir.path().join("factory.yaml");
        let mut text = std::fs::read_to_string(&f)
            .unwrap()
            .replace("\n  runner: linux\n", "\n");
        if let Some(c) = cloud {
            text.push_str(c);
        }
        std::fs::write(&f, text).unwrap();
        let state = state_with(
            dir.path(),
            Options {
                secrets: secrets(),
                ..Options::default()
            },
        );
        state
            .db()
            .put_executor("claude-code", &["claude".to_string()], "test")
            .unwrap();
        let app = server::app(state.clone());
        let (status, reg) = call(
            &app,
            "POST",
            RUNNER_TOKEN,
            "/runners/register",
            json!({ "machine": "build-box", "names": ["host"], "provider": "host",
                    "capabilities": { "os": "linux", "arch": "x86_64", "computerUse": true } }),
        )
        .await;
        assert_eq!(status, 200, "{reg:#}");
        Forge {
            machine: reg["machineId"].as_str().unwrap().to_string(),
            _dir: dir,
            state,
            app,
        }
    }

    async fn get(&self, uri: &str) -> Value {
        let (resp, v) = send_json(&self.app, authed("GET", uri).body(Body::empty()).unwrap()).await;
        assert_eq!(resp.status(), 200, "{v:#}");
        v
    }

    async fn claim(&self) -> Value {
        let (status, body) = call(
            &self.app,
            "POST",
            RUNNER_TOKEN,
            "/sessions/claim",
            json!({ "machineId": self.machine }),
        )
        .await;
        assert_eq!(status, 200, "{body:#}");
        assert_matches_schema("ClaimResponse", &body);
        assert_eq!(body["claimed"], true, "{body:#}");
        body["session"].clone()
    }
}

async fn call(app: &Router, method: &str, token: &str, uri: &str, body: Value) -> (u16, Value) {
    let req = request(method, uri)
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let (resp, v) = send_json(app, req).await;
    (resp.status().as_u16(), v)
}

fn b64() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
}

/// Checks `token` against `jwks` and returns its claims.
fn verify(jwks: &Value, token: &str) -> Value {
    let parts: Vec<&str> = token.split('.').collect();
    let head: Value = serde_json::from_slice(&b64().decode(parts[0]).unwrap()).unwrap();
    assert_eq!(head["alg"], "ES256");
    let jwk = jwks["keys"]
        .as_array()
        .unwrap()
        .iter()
        .find(|k| k["kid"] == head["kid"])
        .expect("the token's key is published");
    let mut point = vec![4u8];
    point.extend(b64().decode(jwk["x"].as_str().unwrap()).unwrap());
    point.extend(b64().decode(jwk["y"].as_str().unwrap()).unwrap());
    UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, point)
        .verify(
            format!("{}.{}", parts[0], parts[1]).as_bytes(),
            &b64().decode(parts[2]).unwrap(),
        )
        .expect("the signature checks against the JWKS");
    serde_json::from_slice(&b64().decode(parts[1]).unwrap()).unwrap()
}

const CLOUD: &str = "cloudProviders:
  gcp:
    projectNumber: \"123456\"
    workloadIdentityFederationPoolId: forge-pool
    workloadIdentityFederationProviderId: forge
    serviceAccountEmail: agent@acme.iam.gserviceaccount.com
  aws:
    roleArn: arn:aws:iam::111122223333:role/forge-agent
";

#[tokio::test]
async fn each_factory_is_an_issuer_and_a_claim_carries_signed_cloud_tokens() {
    let f = Forge::new(Some(CLOUD)).await;
    // Discovery and keys are public.
    let (resp, conf) = send_json(
        &f.app,
        request("GET", "/factories/default/oidc/.well-known/openid-configuration")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(resp.status(), 200, "{conf:#}");
    assert_matches_schema("OidcConfiguration", &conf);
    let api = f.state.config.api.clone();
    assert_eq!(conf["issuer"], format!("{api}/factories/default/oidc"));
    assert_eq!(conf["jwks_uri"], format!("{api}/factories/default/oidc/jwks"));
    let (resp, jwks) = send_json(
        &f.app,
        request("GET", "/factories/default/oidc/jwks")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(resp.status(), 200);
    assert_matches_schema("Jwks", &jwks);
    assert!(!jwks.to_string().contains("\"d\""), "no private part");
    let (resp, _) = send_json(
        &f.app,
        request("GET", "/factories/nope/oidc/jwks").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(resp.status(), 404);

    let (status, run) = call(
        &f.app,
        "POST",
        TOKEN,
        "/factories/default/runs",
        json!({ "intent": "Add --dry-run" }),
    )
    .await;
    assert_eq!(status, 201, "{run:#}");
    let s = f.claim().await;
    // The packet holds the settings and no token.
    let cloud = &s["packet"]["cloud"];
    assert_eq!(cloud["aws"]["roleArn"], "arn:aws:iam::111122223333:role/forge-agent");
    assert!(!s["packet"].to_string().contains("token"));
    assert_eq!(s["platform"]["os"], "linux");
    assert_eq!(s["capabilities"]["computerUse"], false);

    let id = &s["cloudIdentity"];
    let gcp = verify(&jwks, id["gcp"]["token"].as_str().unwrap());
    assert_eq!(gcp["iss"], conf["issuer"]);
    assert_eq!(
        gcp["aud"],
        "https://iam.googleapis.com/projects/123456/locations/global/workloadIdentityPools/forge-pool/providers/forge"
    );
    assert_eq!(
        id["gcp"]["audience"],
        "//iam.googleapis.com/projects/123456/locations/global/workloadIdentityPools/forge-pool/providers/forge"
    );
    assert_eq!(gcp["sub"], "factory:default:worker:foreman");
    assert_eq!(gcp["run"], run["id"]);
    assert_eq!(gcp["stage"], "intake");
    let ttl = gcp["exp"].as_i64().unwrap() - gcp["iat"].as_i64().unwrap();
    assert!(ttl > 0 && ttl <= 300, "short-lived: {ttl}s");
    let aws = verify(&jwks, id["aws"]["token"].as_str().unwrap());
    assert_eq!(aws["aud"], "sts.amazonaws.com");
    assert_eq!(id["aws"]["roleArn"], "arn:aws:iam::111122223333:role/forge-agent");

    // The run view never shows the tokens.
    let view = f
        .get(&format!("/factories/default/runs/{}", run["id"].as_str().unwrap()))
        .await;
    assert!(!view.to_string().contains(id["aws"]["token"].as_str().unwrap()));

    // The runner that holds the lease gets fresh tokens for the same subject; a stale lease does
    // not.
    let sid = s["sessionId"].as_str().unwrap();
    let uri = format!("/sessions/{sid}/cloud-identity");
    let (status, renewed) = call(&f.app, "POST", RUNNER_TOKEN, &uri, json!({ "leaseId": s["leaseId"] })).await;
    assert_eq!(status, 200, "{renewed:#}");
    assert_matches_schema("RenewCloudIdentityResponse", &renewed);
    let again = verify(&jwks, renewed["cloudIdentity"]["aws"]["token"].as_str().unwrap());
    assert_eq!(again["sub"], aws["sub"]);
    assert_eq!(again["session"], aws["session"]);
    assert_eq!(renewed["cloudIdentity"]["gcp"]["audience"], id["gcp"]["audience"]);
    let (status, _) = call(&f.app, "POST", RUNNER_TOKEN, &uri, json!({ "leaseId": "lease_nope" })).await;
    assert_eq!(status, 409);
    // An operator token is not a runner.
    let (status, _) = call(&f.app, "POST", TOKEN, &uri, json!({ "leaseId": s["leaseId"] })).await;
    assert_ne!(status, 200);
}
