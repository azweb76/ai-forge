//! The HTTP client a runner uses, and helpers for its errors.

use crate::client;
use anyhow::Context;
use serde_json::Value;
use std::path::Path;

/// A client for `api` that sends `token` as a bearer token. `ca_cert` is a PEM file with the CA
/// that signed the server's certificate, for a server that uses its own CA.
pub fn client(api: &str, token: &str, ca_cert: Option<&Path>) -> anyhow::Result<client::Client> {
    let mut headers = reqwest::header::HeaderMap::new();
    let mut v = reqwest::header::HeaderValue::from_str(&format!("Bearer {}", token.trim()))
        .context("FORGE_RUNNER_TOKEN is not a valid header value")?;
    v.set_sensitive(true);
    headers.insert(reqwest::header::AUTHORIZATION, v);
    let mut b = reqwest::Client::builder()
        .default_headers(headers)
        .user_agent(concat!("forge-runner/", env!("CARGO_PKG_VERSION")));
    if let Some(path) = ca_cert {
        let pem = std::fs::read(path).with_context(|| format!("read FORGE_CA_CERT {}", path.display()))?;
        let certs = reqwest::Certificate::from_pem_bundle(&pem)
            .with_context(|| format!("{} holds no PEM certificate", path.display()))?;
        for c in certs {
            b = b.add_root_certificate(c);
        }
    }
    Ok(client::Client::new_with_client(api.trim_end_matches('/'), b.build()?))
}

/// The status of an API error, if it was an error response.
pub fn status<T>(r: &Result<T, client::Error<client::ByteStream>>) -> Option<u16> {
    match r {
        Err(client::Error::ErrorResponse(rv)) => Some(rv.status().as_u16()),
        Err(client::Error::UnexpectedResponse(rv)) => Some(rv.status().as_u16()),
        _ => None,
    }
}

/// A readable error for a failed call to `api`.
pub fn describe(api: &str, e: client::Error<client::ByteStream>) -> anyhow::Error {
    match e {
        client::Error::ErrorResponse(rv) => {
            let s = rv.status();
            let hint = match s.as_u16() {
                401 => "; FORGE_RUNNER_TOKEN is not an active runner token",
                403 => "; the token is not bound to every --name",
                421 => "; FORGE_API must be the URL the server was started with",
                _ => "",
            };
            anyhow::anyhow!("{api} answered {s}{hint}")
        }
        client::Error::CommunicationError(e) => {
            anyhow::anyhow!("could not reach {api}: {e:#}. Is `forge serve` running?")
        }
        e => anyhow::anyhow!("{api}: {e}"),
    }
}

/// Reads a problem body from an error response, for the claim refusal.
pub async fn problem(e: client::Error<client::ByteStream>) -> Option<(u16, Value)> {
    use futures_util::TryStreamExt;
    let client::Error::ErrorResponse(rv) = e else {
        return None;
    };
    let status = rv.status().as_u16();
    let body: Vec<u8> = rv
        .into_inner()
        .into_inner()
        .try_fold(Vec::new(), |mut acc, chunk| async move {
            acc.extend_from_slice(&chunk);
            Ok(acc)
        })
        .await
        .ok()?;
    Some((status, serde_json::from_slice(&body).unwrap_or(Value::Null)))
}

/// Builds a generated request type from JSON, which takes care of its constrained strings.
pub fn body<T: serde::de::DeserializeOwned>(v: Value) -> anyhow::Result<T> {
    serde_json::from_value(v).context("build the request")
}
