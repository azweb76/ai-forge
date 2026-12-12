//! Phase 8: `forge serve` as an OpenID Connect issuer for sessions.
//!
//! Each factory is its own issuer, `{FORGE_API}/factories/{factory}/oidc`, so a cloud provider
//! that trusts one factory's issuer does not trust another factory's sessions. Every issuer
//! publishes `/.well-known/openid-configuration` and a JWKS. At claim time the server signs a
//! short-lived ES256 token for each cloud provider in the run's `cloudProviders`, with the run,
//! stage, and worker as claims. The runner exchanges it; the agent never sees it.
//!
//! The signing key is P-256, kept in a PKCS#8 file beside the database (mode 0600), or in memory
//! for a server with no key file. It is never stored in SQLite.

use base64::Engine;
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::path::Path;

/// How long a session token is valid.
pub const TOKEN_SECONDS: i64 = 300;
/// The audience of a token for `cloudProviders.aws`, as an IAM OIDC provider's client id.
pub const AWS_AUDIENCE: &str = "sts.amazonaws.com";

fn b64() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
}

pub struct Signer {
    key: EcdsaKeyPair,
    kid: String,
    rng: SystemRandom,
}

impl Signer {
    /// A key that lives only as long as this process.
    pub fn ephemeral() -> Signer {
        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).expect("generate a P-256 key");
        Signer::from_pkcs8(pkcs8.as_ref()).expect("a fresh key parses")
    }

    /// Reads the key at `path`, or makes one there (mode 0600) when the file does not exist.
    pub fn load_or_create(path: &Path) -> anyhow::Result<Signer> {
        use anyhow::Context;
        match std::fs::read(path) {
            Ok(bytes) => {
                Signer::from_pkcs8(&bytes).with_context(|| format!("{} is not a PKCS#8 P-256 key", path.display()))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let rng = SystemRandom::new();
                let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng)
                    .map_err(|_| anyhow::anyhow!("could not generate the OIDC signing key"))?;
                let mut opts = std::fs::OpenOptions::new();
                opts.write(true).create_new(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    opts.mode(0o600);
                }
                let mut f = opts
                    .open(path)
                    .with_context(|| format!("create the OIDC signing key {}", path.display()))?;
                std::io::Write::write_all(&mut f, pkcs8.as_ref())?;
                Signer::from_pkcs8(pkcs8.as_ref())
            }
            Err(e) => Err(e).with_context(|| format!("read the OIDC signing key {}", path.display())),
        }
    }

    fn from_pkcs8(bytes: &[u8]) -> anyhow::Result<Signer> {
        let rng = SystemRandom::new();
        let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, bytes, &rng)
            .map_err(|_| anyhow::anyhow!("not a P-256 key"))?;
        // RFC 7638 thumbprint, so the id follows the key.
        let (x, y) = coordinates(key.public_key().as_ref());
        let canonical = format!(r#"{{"crv":"P-256","kty":"EC","x":"{x}","y":"{y}"}}"#);
        let kid = b64().encode(Sha256::digest(canonical.as_bytes()));
        Ok(Signer { key, kid, rng })
    }

    pub fn kid(&self) -> &str {
        &self.kid
    }

    /// The JWKS every issuer publishes.
    pub fn jwks(&self) -> Value {
        let (x, y) = coordinates(self.key.public_key().as_ref());
        json!({ "keys": [{
            "kty": "EC",
            "crv": "P-256",
            "x": x,
            "y": y,
            "use": "sig",
            "alg": "ES256",
            "kid": self.kid,
        }] })
    }

    /// The uncompressed public point, for tests that check a signature.
    pub fn public_key(&self) -> Vec<u8> {
        self.key.public_key().as_ref().to_vec()
    }

    /// A compact JWS (ES256) over `claims`.
    pub fn sign(&self, claims: &Value) -> String {
        let header = json!({ "alg": "ES256", "typ": "JWT", "kid": self.kid });
        let input = format!(
            "{}.{}",
            b64().encode(header.to_string()),
            b64().encode(claims.to_string())
        );
        let sig = self.key.sign(&self.rng, input.as_bytes()).expect("ES256 signing");
        format!("{input}.{}", b64().encode(sig.as_ref()))
    }
}

fn coordinates(point: &[u8]) -> (String, String) {
    // 0x04 || X (32) || Y (32)
    (b64().encode(&point[1..33]), b64().encode(&point[33..65]))
}

/// The issuer URL of a factory.
pub fn issuer(api: &str, factory: &str) -> String {
    format!("{}/factories/{factory}/oidc", api.trim_end_matches('/'))
}

/// The discovery document of a factory's issuer.
pub fn configuration(api: &str, factory: &str) -> Value {
    let iss = issuer(api, factory);
    json!({
        "issuer": iss,
        "jwks_uri": format!("{iss}/jwks"),
        "response_types_supported": ["id_token"],
        "subject_types_supported": ["public"],
        "id_token_signing_alg_values_supported": ["ES256"],
        "claims_supported": [
            "iss", "sub", "aud", "iat", "nbf", "exp", "jti",
            "factory", "run", "stage", "worker", "session", "kind"
        ],
    })
}

/// The GCP audience for a workload identity provider.
pub fn gcp_audience(gcp: &Map<String, Value>) -> String {
    let s = |k: &str| gcp.get(k).and_then(Value::as_str).unwrap_or_default();
    format!(
        "//iam.googleapis.com/projects/{}/locations/global/workloadIdentityPools/{}/providers/{}",
        s("projectNumber"),
        s("workloadIdentityFederationPoolId"),
        s("workloadIdentityFederationProviderId")
    )
}

/// Who a session is, for its tokens.
pub struct Subject<'a> {
    pub factory: &'a str,
    pub run: &'a str,
    pub stage: &'a str,
    pub worker: &'a str,
    pub session: &'a str,
    pub attempt: i64,
    pub kind: &'a str,
}

/// The claims of one token. `sub` names the factory and worker, so a trust policy can pin both.
pub fn claims(api: &str, who: &Subject, audience: &str, now_s: i64) -> Value {
    json!({
        "iss": issuer(api, who.factory),
        "sub": format!("factory:{}:worker:{}", who.factory, who.worker),
        "aud": audience,
        "iat": now_s,
        "nbf": now_s - 30,
        "exp": now_s + TOKEN_SECONDS,
        "jti": format!("{}-{}", who.session, who.attempt),
        "factory": who.factory,
        "run": who.run,
        "stage": who.stage,
        "worker": who.worker,
        "session": who.session,
        "kind": who.kind,
    })
}

/// The `cloudIdentity` of a claim: one signed token per provider the packet's `cloud` names.
/// The provider settings travel with it so the runner needs nothing else.
pub fn identity(signer: &Signer, api: &str, who: &Subject, cloud: &Value, now_s: i64) -> Option<Value> {
    let cloud = cloud.as_object()?;
    let mut out = Map::new();
    if let Some(gcp) = cloud.get("gcp").and_then(Value::as_object) {
        // GCP's default allowed audience is the provider's full resource name over https.
        let audience = gcp_audience(gcp);
        let aud = format!("https:{audience}");
        let mut g = gcp.clone();
        g.retain(|k, _| !k.starts_with("x-"));
        g.insert("audience".into(), json!(audience));
        g.insert("token".into(), json!(signer.sign(&claims(api, who, &aud, now_s))));
        out.insert("gcp".into(), Value::Object(g));
    }
    if let Some(aws) = cloud.get("aws").and_then(Value::as_object) {
        let mut a = aws.clone();
        a.retain(|k, _| !k.starts_with("x-"));
        a.insert(
            "token".into(),
            json!(signer.sign(&claims(api, who, AWS_AUDIENCE, now_s))),
        );
        out.insert("aws".into(), Value::Object(a));
    }
    (!out.is_empty()).then_some(Value::Object(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey};

    #[test]
    fn tokens_verify_against_the_jwks() {
        let s = Signer::ephemeral();
        let who = Subject {
            factory: "payments",
            run: "run_1",
            stage: "implement",
            worker: "implementer",
            session: "ses_1",
            attempt: 1,
            kind: "stage",
        };
        let t = s.sign(&claims("https://forge.example", &who, AWS_AUDIENCE, 1000));
        let parts: Vec<&str> = t.split('.').collect();
        assert_eq!(parts.len(), 3);
        let body: Value = serde_json::from_slice(&b64().decode(parts[1]).unwrap()).unwrap();
        assert_eq!(body["iss"], "https://forge.example/factories/payments/oidc");
        assert_eq!(body["sub"], "factory:payments:worker:implementer");
        assert_eq!(body["exp"], 1000 + TOKEN_SECONDS);
        let head: Value = serde_json::from_slice(&b64().decode(parts[0]).unwrap()).unwrap();
        assert_eq!(head["kid"], s.kid());
        // Rebuild the key from the published JWK and check the signature.
        let jwk = &s.jwks()["keys"][0];
        let mut point = vec![4u8];
        point.extend(b64().decode(jwk["x"].as_str().unwrap()).unwrap());
        point.extend(b64().decode(jwk["y"].as_str().unwrap()).unwrap());
        let key = UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, point);
        let input = format!("{}.{}", parts[0], parts[1]);
        key.verify(input.as_bytes(), &b64().decode(parts[2]).unwrap()).unwrap();
        assert!(key.verify(b"tampered", &b64().decode(parts[2]).unwrap()).is_err());
    }

    #[test]
    fn the_key_file_is_reused() {
        let dir = std::env::temp_dir().join(format!("forge-oidc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("key");
        let a = Signer::load_or_create(&path).unwrap();
        let b = Signer::load_or_create(&path).unwrap();
        assert_eq!(a.kid(), b.kid());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn identity_per_provider() {
        let s = Signer::ephemeral();
        let who = Subject {
            factory: "default",
            run: "r",
            stage: "s",
            worker: "w",
            session: "x",
            attempt: 1,
            kind: "stage",
        };
        let cloud = json!({
            "gcp": { "projectNumber": "123", "workloadIdentityFederationPoolId": "pool",
                     "workloadIdentityFederationProviderId": "forge" },
            "aws": { "roleArn": "arn:aws:iam::1:role/r" },
        });
        let id = identity(&s, "http://127.0.0.1:1", &who, &cloud, 0).unwrap();
        assert_eq!(
            id["gcp"]["audience"],
            "//iam.googleapis.com/projects/123/locations/global/workloadIdentityPools/pool/providers/forge"
        );
        assert!(id["aws"]["token"].as_str().unwrap().split('.').count() == 3);
        assert!(identity(&s, "x", &who, &json!({}), 0).is_none());
    }
}
