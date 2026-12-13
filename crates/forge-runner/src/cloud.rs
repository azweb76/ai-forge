//! Cloud credentials for a session (phase 8).
//!
//! The claim carries one short-lived token per cloud provider, signed by the factory's OIDC
//! issuer. The runner exchanges it on this machine and gives the agent only what comes back, as
//! files in the secrets directory:
//!
//! - GCP: the STS token exchange through the workload identity pool and provider, then, when
//!   `serviceAccountEmail` is set, `generateAccessToken` for that service account. The access token
//!   goes to `FORGE_GCP_ACCESS_TOKEN`; `CLOUDSDK_AUTH_ACCESS_TOKEN_FILE` names it.
//! - AWS: `AssumeRoleWithWebIdentity` on `roleArn`. The temporary keys go to
//!   `FORGE_AWS_CREDENTIALS` as `credential_process` JSON with their `Expiration`, and
//!   `FORGE_AWS_CONFIG` holds a profile whose `credential_process` prints that file.
//!   `AWS_CONFIG_FILE` and `AWS_SHARED_CREDENTIALS_FILE` both name the profile, so the SDKs and the
//!   CLI read the keys through the process and ask again when they expire.
//!
//! The OIDC token itself never reaches the agent, and none of this goes back to the server: the
//! runner redacts the values from the log and the result. Credentials last an hour; while the
//! session runs, the runner asks `renewCloudIdentity` for fresh tokens every 45 minutes
//! (`FORGE_RUNNER_CLOUD_REFRESH_SECONDS`), exchanges them again, and rewrites the files.

use crate::client::types;
use anyhow::{Context, bail};
use serde_json::{Value, json};
use std::time::Duration;

pub const GCP_SECRET: &str = "FORGE_GCP_ACCESS_TOKEN";
pub const AWS_SECRET: &str = "FORGE_AWS_CREDENTIALS";
pub const AWS_CONFIG: &str = "FORGE_AWS_CONFIG";

/// The AWS profile: no keys, only a process that prints the current ones. The path comes from
/// `FORGE_SECRETS_DIR`, which the agent's environment always has.
pub const AWS_PROFILE: &str =
    "[default]\ncredential_process = sh -c 'cat \"$FORGE_SECRETS_DIR/FORGE_AWS_CREDENTIALS\"'\n";

/// How often the runner renews a session's cloud credentials.
pub fn refresh_every() -> Duration {
    std::env::var("FORGE_RUNNER_CLOUD_REFRESH_SECONDS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|s| *s > 0)
        .map(Duration::from_secs)
        .unwrap_or(Duration::from_secs(45 * 60))
}

/// Endpoints, overridable for tests and for private service endpoints.
#[derive(Clone)]
pub struct Endpoints {
    pub gcp_sts: String,
    pub gcp_iam: String,
    pub aws_sts: String,
}

impl Endpoints {
    pub fn from_env() -> Endpoints {
        let var = |k: &str, d: &str| {
            std::env::var(k)
                .ok()
                .filter(|v| !v.trim().is_empty())
                .unwrap_or_else(|| d.to_string())
                .trim_end_matches('/')
                .to_string()
        };
        Endpoints {
            gcp_sts: var("FORGE_RUNNER_GCP_STS_URL", "https://sts.googleapis.com"),
            gcp_iam: var("FORGE_RUNNER_GCP_IAM_URL", "https://iamcredentials.googleapis.com"),
            aws_sts: var("FORGE_RUNNER_AWS_STS_URL", "https://sts.amazonaws.com"),
        }
    }
}

/// The secrets a session gets from its cloud identity: `(name, value)`.
pub async fn exchange(
    http: &reqwest::Client,
    ep: &Endpoints,
    session: &str,
    id: &types::CloudIdentity,
) -> anyhow::Result<Vec<(String, String)>> {
    let mut out = Vec::new();
    if let Some(g) = &id.gcp {
        let token = gcp(http, ep, g).await.context("GCP workload identity")?;
        out.push((GCP_SECRET.to_string(), token));
    }
    if let Some(a) = &id.aws {
        let ini = aws(http, ep, session, a)
            .await
            .context("AWS AssumeRoleWithWebIdentity")?;
        out.push((AWS_SECRET.to_string(), ini));
        out.push((AWS_CONFIG.to_string(), AWS_PROFILE.to_string()));
    }
    Ok(out)
}

async fn gcp(http: &reqwest::Client, ep: &Endpoints, g: &types::CloudIdentityGcp) -> anyhow::Result<String> {
    let scope = "https://www.googleapis.com/auth/cloud-platform";
    let r = http
        .post(format!("{}/v1/token", ep.gcp_sts))
        .json(&json!({
            "grantType": "urn:ietf:params:oauth:grant-type:token-exchange",
            "audience": g.audience,
            "scope": scope,
            "requestedTokenType": "urn:ietf:params:oauth:token-type:access_token",
            "subjectToken": g.token,
            "subjectTokenType": "urn:ietf:params:oauth:token-type:jwt",
        }))
        .send()
        .await
        .context("reach the STS endpoint")?;
    let federated = token_field(r, "access_token").await.context("the STS token exchange")?;
    let Some(sa) = g.service_account_email.as_deref().filter(|s| !s.is_empty()) else {
        return Ok(federated);
    };
    let r = http
        .post(format!(
            "{}/v1/projects/-/serviceAccounts/{}:generateAccessToken",
            ep.gcp_iam, sa
        ))
        .bearer_auth(&federated)
        .json(&json!({ "scope": [scope], "lifetime": "3600s" }))
        .send()
        .await
        .context("reach the IAM credentials endpoint")?;
    token_field(r, "accessToken")
        .await
        .with_context(|| format!("impersonate {sa}"))
}

/// Reads `field` from a JSON answer, or says what the endpoint answered.
async fn token_field(r: reqwest::Response, field: &str) -> anyhow::Result<String> {
    let status = r.status();
    let text = r.text().await.unwrap_or_default();
    if !status.is_success() {
        bail!("answered {status}: {}", short(&text));
    }
    let v: Value = serde_json::from_str(&text).context("the answer is not JSON")?;
    v.get(field)
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .with_context(|| format!("the answer has no {field}"))
}

async fn aws(
    http: &reqwest::Client,
    ep: &Endpoints,
    session: &str,
    a: &types::CloudIdentityAws,
) -> anyhow::Result<String> {
    // The session name shows in CloudTrail; AWS allows 2 to 64 of [\w+=,.@-].
    let name: String = format!("forge-{session}")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || "_+=,.@-".contains(*c))
        .take(64)
        .collect();
    let r = http
        .get(format!("{}/", ep.aws_sts))
        .query(&[
            ("Action", "AssumeRoleWithWebIdentity"),
            ("Version", "2011-06-15"),
            ("RoleArn", a.role_arn.as_str()),
            ("RoleSessionName", name.as_str()),
            ("WebIdentityToken", a.token.as_str()),
            ("DurationSeconds", "3600"),
        ])
        .send()
        .await
        .context("reach the STS endpoint")?;
    let status = r.status();
    let text = r.text().await.unwrap_or_default();
    if !status.is_success() {
        bail!("answered {status}: {}", short(&text));
    }
    let field = |tag: &str| xml_field(&text, tag).with_context(|| format!("the answer has no {tag}"));
    let (key, secret, token) = (field("AccessKeyId")?, field("SecretAccessKey")?, field("SessionToken")?);
    let mut creds = json!({
        "Version": 1,
        "AccessKeyId": key,
        "SecretAccessKey": secret,
        "SessionToken": token,
    });
    if let Some(exp) = xml_field(&text, "Expiration") {
        creds["Expiration"] = json!(exp);
    }
    Ok(format!("{}\n", serde_json::to_string_pretty(&creds)?))
}

fn xml_field(text: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let start = text.find(&open)? + open.len();
    let end = start + text[start..].find(&format!("</{tag}>"))?;
    let v = text[start..end].trim();
    (!v.is_empty()).then(|| v.to_string())
}

fn short(s: &str) -> String {
    let s = s.trim();
    let mut end = s.len().min(300);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

/// The environment that points cloud tools at the credential files, for the secrets that exist.
pub fn env(secrets: &[&str], path: impl Fn(&str) -> String) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if secrets.contains(&GCP_SECRET) {
        out.push(("CLOUDSDK_AUTH_ACCESS_TOKEN_FILE".into(), path(GCP_SECRET)));
    }
    if secrets.contains(&AWS_CONFIG) {
        out.push(("AWS_CONFIG_FILE".into(), path(AWS_CONFIG)));
        out.push(("AWS_SHARED_CREDENTIALS_FILE".into(), path(AWS_CONFIG)));
    }
    out
}

/// A client for the cloud endpoints.
pub fn client() -> anyhow::Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .user_agent(concat!("forge-runner/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(30))
        .build()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_fields() {
        let x = "<Credentials><AccessKeyId>AK</AccessKeyId><SecretAccessKey> s </SecretAccessKey></Credentials>";
        assert_eq!(xml_field(x, "AccessKeyId").as_deref(), Some("AK"));
        assert_eq!(xml_field(x, "SecretAccessKey").as_deref(), Some("s"));
        assert_eq!(xml_field(x, "SessionToken"), None);
    }

    #[test]
    fn env_follows_the_secrets() {
        let e = env(&[AWS_SECRET, AWS_CONFIG], |n| format!("/s/{n}"));
        assert_eq!(
            e,
            [
                ("AWS_CONFIG_FILE".to_string(), "/s/FORGE_AWS_CONFIG".to_string()),
                (
                    "AWS_SHARED_CREDENTIALS_FILE".to_string(),
                    "/s/FORGE_AWS_CONFIG".to_string()
                ),
            ]
        );
        assert!(env(&[], |n| n.to_string()).is_empty());
    }
}
