//! Phase 5 intake: who may send a delivery, what event it is, and whether an automation's
//! filter matches it.
//!
//! A delivery is untrusted even after its signature checks out: a valid signature proves the
//! sender, not the content (see `design/security.md`). Nothing here reads a delivery as an
//! instruction. The parts an automation's filter matched, and the event's title and body, become
//! the run's `materials.delivery`.

use axum::http::HeaderMap;
use base64::Engine;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

/// How far a signed timestamp may be from the server's clock.
pub const MAX_SKEW_SECONDS: i64 = 300;
/// Longest text a delivery puts in a packet's materials.
pub const MAX_MATERIAL: usize = 64 * 1024;
/// Signature schemes `authMode: signature` accepts.
pub const SIGNATURE_SCHEMES: [&str; 5] = ["github", "sentry", "standard-webhooks", "stripe", "pagerduty"];
/// First-party providers `ingestProviderEvent` accepts.
pub const EVENT_PROVIDERS: [&str; 5] = ["github", "gitlab", "slack", "linear", "jira"];

// ---- HMAC ----------------------------------------------------------------------------------

/// HMAC-SHA256 (RFC 2104).
pub fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut k = [0u8; BLOCK];
    if key.len() > BLOCK {
        k[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    inner.update(k.map(|b| b ^ 0x36));
    inner.update(message);
    let inner = inner.finalize();
    let mut outer = Sha256::new();
    outer.update(k.map(|b| b ^ 0x5c));
    outer.update(inner);
    outer.finalize().into()
}

/// Compares without an early exit on content.
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

// ---- authentication ------------------------------------------------------------------------

/// What came with a delivery.
pub struct Incoming<'a> {
    pub headers: &'a HeaderMap,
    /// The raw query string, without `?`.
    pub query: Option<&'a str>,
    pub body: &'a [u8],
    /// Unix seconds.
    pub now: i64,
}

impl Incoming<'_> {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|v| v.to_str().ok()).map(str::trim)
    }

    fn fresh(&self, ts: &str) -> Result<(), String> {
        let t: i64 = ts
            .trim()
            .parse()
            .map_err(|_| "the signature timestamp is not a number".to_string())?;
        if (self.now - t).abs() > MAX_SKEW_SECONDS {
            return Err("the signature timestamp is more than five minutes from the server's clock".into());
        }
        Ok(())
    }
}

/// Why a delivery was refused. The sender gets a 401 either way; the detail goes to the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// The credential is missing or wrong.
    Credential(String),
    /// The factory's own setup cannot check it (an unknown scheme, a missing secret).
    Setup(String),
}

/// Checks a delivery for `webhooks/<name>.yaml` (`doc`) against the secret `secret`.
pub fn check_webhook(doc: &Value, secret: Option<&str>, inc: &Incoming) -> Result<(), Refused> {
    let secret_name = doc.get("secretName").and_then(Value::as_str).unwrap_or("");
    let Some(secret) = secret.filter(|s| !s.is_empty()) else {
        return Err(Refused::Setup(format!(
            "the secret `{secret_name}` is not set in forge serve's environment"
        )));
    };
    match doc.get("authMode").and_then(Value::as_str).unwrap_or("token") {
        "token" => {
            let given = inc
                .header("authorization")
                .and_then(|v| v.split_once(' '))
                .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
                .map(|(_, t)| t.trim());
            match given {
                Some(t) if ct_eq(t.as_bytes(), secret.as_bytes()) => Ok(()),
                Some(_) => Err(Refused::Credential("the bearer token is wrong".into())),
                None => Err(Refused::Credential("the delivery has no bearer token".into())),
            }
        }
        "url-token" => {
            let given = inc.query.and_then(|q| {
                q.split('&').find_map(|kv| {
                    let (k, v) = kv.split_once('=')?;
                    (k == "token").then(|| percent_decode(v))
                })
            });
            match given {
                Some(t) if ct_eq(t.as_bytes(), secret.as_bytes()) => Ok(()),
                Some(_) => Err(Refused::Credential("the URL token is wrong".into())),
                None => Err(Refused::Credential("the delivery URL has no token".into())),
            }
        }
        "signature" => {
            let scheme = doc.get("signatureScheme").and_then(Value::as_str).unwrap_or("");
            check_signature(scheme, secret, inc)
        }
        other => Err(Refused::Setup(format!("authMode `{other}` is not supported"))),
    }
}

pub(crate) fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let decoded = (b[i] == b'%')
            .then(|| b.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (b[i], decoded) {
            (_, Some(v)) => {
                out.push(v);
                i += 3;
            }
            (b'+', None) => {
                out.push(b' ');
                i += 1;
            }
            (c, None) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Slack's form-encoded deliveries, a slash command or an interactive payload, as one JSON shape
/// that reads like an Events API callback: `type` and `event.type` are `slash_command` or the
/// interaction's own type (`block_actions`, `view_submission`, `shortcut`, `message_action`), and
/// `event` carries `user`, `channel`, `text` and, for a slash command, `command`. The interaction
/// itself is kept under `interaction`. `Err` is a 400 detail.
pub fn slack_form(body: &[u8]) -> Result<Value, String> {
    let text = std::str::from_utf8(body).map_err(|_| "the Slack form is not UTF-8".to_string())?;
    let mut form = Map::new();
    for pair in text.split('&').filter(|p| !p.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        form.insert(percent_decode(k), json!(percent_decode(v)));
    }
    let f = |k: &str| form.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    if let Some(raw) = form.get("payload").and_then(Value::as_str) {
        let i: Value =
            serde_json::from_str(raw).map_err(|e| format!("the Slack interaction payload is not JSON: {e}"))?;
        let s = |ptr: &str| i.pointer(ptr).and_then(Value::as_str).unwrap_or("").to_string();
        let kind = s("/type");
        if kind.is_empty() {
            return Err("the Slack interaction has no type".into());
        }
        // The words a person chose or typed: the message, the buttons' values, the form's fields.
        let mut words: Vec<String> = Vec::new();
        for ptr in ["/message/text", "/callback_id"] {
            let t = s(ptr);
            if !t.is_empty() {
                words.push(t);
            }
        }
        for a in i.pointer("/actions").and_then(Value::as_array).into_iter().flatten() {
            for ptr in ["/value", "/selected_option/value", "/text/text"] {
                if let Some(t) = a.pointer(ptr).and_then(Value::as_str) {
                    words.push(t.to_string());
                }
            }
        }
        if let Some(blocks) = i.pointer("/view/state/values").and_then(Value::as_object) {
            for fields in blocks.values().filter_map(Value::as_object) {
                for field in fields.values() {
                    for ptr in ["/value", "/selected_option/value"] {
                        if let Some(t) = field.pointer(ptr).and_then(Value::as_str) {
                            words.push(t.to_string());
                        }
                    }
                }
            }
        }
        let channel = Some(s("/channel/id"))
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| s("/container/channel_id"));
        return Ok(json!({
            "type": kind,
            "trigger_id": s("/trigger_id"),
            "event": {
                "type": kind,
                "user": s("/user/id"),
                "channel": channel,
                "text": words.join("\n"),
            },
            "interaction": i,
        }));
    }
    if f("command").is_empty() {
        return Err("the Slack form is neither a slash command nor an interaction".into());
    }
    Ok(json!({
        "type": "slash_command",
        "trigger_id": f("trigger_id"),
        "team_id": f("team_id"),
        "event": {
            "type": "slash_command",
            "command": f("command"),
            "text": f("text"),
            "user": f("user_id"),
            "channel": f("channel_id"),
        },
    }))
}

/// Checks a signed delivery under `scheme`.
pub fn check_signature(scheme: &str, secret: &str, inc: &Incoming) -> Result<(), Refused> {
    let missing = |h: &str| Refused::Credential(format!("the delivery has no {h} header"));
    let wrong = || Refused::Credential("the signature does not match".into());
    let stale = |e: String| Refused::Credential(e);
    let mac = |msg: &[u8]| hmac_sha256(secret.as_bytes(), msg);
    match scheme {
        "github" => {
            let sig = inc
                .header("x-hub-signature-256")
                .ok_or_else(|| missing("X-Hub-Signature-256"))?;
            let given = sig.strip_prefix("sha256=").and_then(unhex).ok_or_else(wrong)?;
            ct_eq(&given, &mac(inc.body)).then_some(()).ok_or_else(wrong)
        }
        "sentry" => {
            let sig = inc
                .header("sentry-hook-signature")
                .ok_or_else(|| missing("Sentry-Hook-Signature"))?;
            let given = unhex(sig).ok_or_else(wrong)?;
            if !ct_eq(&given, &mac(inc.body)) {
                return Err(wrong());
            }
            match inc.header("sentry-hook-timestamp") {
                Some(ts) => inc.fresh(ts).map_err(stale),
                None => Ok(()),
            }
        }
        "stripe" => {
            let header = inc
                .header("stripe-signature")
                .ok_or_else(|| missing("Stripe-Signature"))?;
            let mut t = None;
            let mut sigs = Vec::new();
            for part in header.split(',') {
                match part.trim().split_once('=') {
                    Some(("t", v)) => t = Some(v.to_string()),
                    Some(("v1", v)) => sigs.extend(unhex(v)),
                    _ => {}
                }
            }
            let t = t.ok_or_else(wrong)?;
            let mut msg = format!("{t}.").into_bytes();
            msg.extend_from_slice(inc.body);
            let want = mac(&msg);
            if !sigs.iter().any(|s| ct_eq(s, &want)) {
                return Err(wrong());
            }
            inc.fresh(&t).map_err(stale)
        }
        "standard-webhooks" => {
            let id = inc.header("webhook-id").ok_or_else(|| missing("webhook-id"))?;
            let ts = inc
                .header("webhook-timestamp")
                .ok_or_else(|| missing("webhook-timestamp"))?;
            let header = inc
                .header("webhook-signature")
                .ok_or_else(|| missing("webhook-signature"))?;
            let b64 = base64::engine::general_purpose::STANDARD;
            let key = match secret.strip_prefix("whsec_") {
                Some(k) => b64
                    .decode(k)
                    .map_err(|_| Refused::Setup("the whsec_ secret is not base64".into()))?,
                None => secret.as_bytes().to_vec(),
            };
            let mut msg = format!("{id}.{ts}.").into_bytes();
            msg.extend_from_slice(inc.body);
            let want = hmac_sha256(&key, &msg);
            let ok = header.split_whitespace().any(|s| {
                s.strip_prefix("v1,")
                    .and_then(|v| b64.decode(v).ok())
                    .is_some_and(|v| ct_eq(&v, &want))
            });
            if !ok {
                return Err(wrong());
            }
            inc.fresh(ts).map_err(stale)
        }
        "pagerduty" => {
            let header = inc
                .header("x-pagerduty-signature")
                .ok_or_else(|| missing("X-PagerDuty-Signature"))?;
            let want = mac(inc.body);
            header
                .split(',')
                .filter_map(|s| s.trim().strip_prefix("v1=").and_then(unhex))
                .any(|s| ct_eq(&s, &want))
                .then_some(())
                .ok_or_else(wrong)
        }
        other => Err(Refused::Setup(format!(
            "signatureScheme `{other}` is not one Forge checks ({})",
            SIGNATURE_SCHEMES.join(", ")
        ))),
    }
}

/// Checks a delivery for `ingestProviderEvent`. GitHub uses the webhook scheme of the same name;
/// GitLab sends its secret token as is; Slack, Linear and Jira each sign their own way (phase 8).
pub fn check_provider(provider: &str, secret: &str, inc: &Incoming) -> Result<(), Refused> {
    let missing = |h: &str| Refused::Credential(format!("the delivery has no {h} header"));
    let wrong = || Refused::Credential("the signature does not match".into());
    let mac = |msg: &[u8]| hmac_sha256(secret.as_bytes(), msg);
    match provider {
        "github" => check_signature("github", secret, inc),
        // https://docs.gitlab.com/user/project/integrations/webhooks/#create-a-webhook: the
        // project's secret token comes back unchanged in `X-Gitlab-Token`.
        "gitlab" => {
            let token = inc.header("x-gitlab-token").ok_or_else(|| missing("X-Gitlab-Token"))?;
            ct_eq(token.as_bytes(), secret.as_bytes())
                .then_some(())
                .ok_or_else(|| Refused::Credential("the token does not match".into()))
        }
        // https://api.slack.com/authentication/verifying-requests-from-slack
        "slack" => {
            let ts = inc
                .header("x-slack-request-timestamp")
                .ok_or_else(|| missing("X-Slack-Request-Timestamp"))?;
            let sig = inc
                .header("x-slack-signature")
                .ok_or_else(|| missing("X-Slack-Signature"))?;
            let given = sig.strip_prefix("v0=").and_then(unhex).ok_or_else(wrong)?;
            let mut msg = format!("v0:{ts}:").into_bytes();
            msg.extend_from_slice(inc.body);
            if !ct_eq(&given, &mac(&msg)) {
                return Err(wrong());
            }
            inc.fresh(ts).map_err(Refused::Credential)
        }
        // Linear signs the raw body and puts `webhookTimestamp` (milliseconds) in it.
        "linear" => {
            let sig = inc
                .header("linear-signature")
                .ok_or_else(|| missing("Linear-Signature"))?;
            let given = unhex(sig).ok_or_else(wrong)?;
            if !ct_eq(&given, &mac(inc.body)) {
                return Err(wrong());
            }
            let ts = serde_json::from_slice::<Value>(inc.body)
                .ok()
                .and_then(|v| v.get("webhookTimestamp").and_then(Value::as_i64))
                .ok_or_else(|| Refused::Credential("the delivery has no webhookTimestamp".into()))?;
            inc.fresh(&(ts / 1000).to_string()).map_err(Refused::Credential)
        }
        // A Jira Cloud webhook with a secret sends `X-Hub-Signature: sha256=<hex>`.
        "jira" => {
            let sig = inc
                .header("x-hub-signature")
                .ok_or_else(|| missing("X-Hub-Signature"))?;
            let given = sig.strip_prefix("sha256=").and_then(unhex).ok_or_else(wrong)?;
            ct_eq(&given, &mac(inc.body)).then_some(()).ok_or_else(wrong)
        }
        other => Err(Refused::Setup(format!("Forge takes no `{other}` provider events"))),
    }
}

/// What a signed provider delivery is, once its signature checks out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderDelivery {
    /// Answered at once and not recorded, such as GitHub's `ping` or Slack's
    /// `url_verification`. The value is the response body.
    Handshake(Value),
    /// An event: its Forge name, whether Forge dispatches it, and its idempotency key.
    Event {
        event: String,
        supported: bool,
        delivery_id: Option<String>,
    },
}

/// Names a provider delivery. `Err` is a 400 detail.
pub fn provider_delivery(provider: &str, headers: &HeaderMap, payload: &Value) -> Result<ProviderDelivery, String> {
    let s = |v: &Value, ptr: &str| {
        v.pointer(ptr)
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
            .to_string()
    };
    match provider {
        "github" => {
            let kind = headers
                .get("x-github-event")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .trim()
                .to_string();
            if kind == "ping" {
                return Ok(ProviderDelivery::Handshake(
                    json!({ "status": "ping", "duplicate": false, "runs": [] }),
                ));
            }
            if kind.is_empty() {
                return Err("the delivery has no X-GitHub-Event header".into());
            }
            let (event, supported) = github_event(&kind, payload);
            Ok(ProviderDelivery::Event {
                event,
                supported,
                delivery_id: delivery_id(headers, Some("x-github-delivery")),
            })
        }
        // Events by `object_kind`. Merge requests and issues carry their action in the name, as
        // GitHub's do: `merge_request_opened`, `issue_closed`. A comment is `note_created`.
        "gitlab" => {
            let kind = s(payload, "/object_kind");
            if kind.is_empty() {
                return Err("the GitLab delivery has no object_kind".into());
            }
            let action = s(payload, "/object_attributes/action");
            let (event, supported) = match kind.as_str() {
                "merge_request" | "issue" | "work_item" => {
                    let past = match action.as_str() {
                        "open" => "opened",
                        "close" => "closed",
                        "reopen" => "reopened",
                        "update" => "updated",
                        "merge" => "merged",
                        "approved" | "approval" => "approved",
                        "unapproved" | "unapproval" => "unapproved",
                        "" => "updated",
                        other => other,
                    };
                    let kind = if kind == "work_item" { "issue" } else { kind.as_str() };
                    (format!("{kind}_{past}"), true)
                }
                "note" => ("note_created".to_string(), true),
                "push" => ("push".to_string(), true),
                other => (other.to_string(), false),
            };
            let id = delivery_id(headers, Some("x-gitlab-event-uuid"))
                .or_else(|| delivery_id(headers, Some("idempotency-key")));
            Ok(ProviderDelivery::Event {
                event,
                supported,
                delivery_id: id,
            })
        }
        "slack" => match s(payload, "/type").as_str() {
            "url_verification" => Ok(ProviderDelivery::Handshake(
                json!({ "challenge": s(payload, "/challenge") }),
            )),
            "event_callback" => {
                let event = s(payload, "/event/type");
                if event.is_empty() {
                    return Err("the Slack event has no event.type".into());
                }
                let id = s(payload, "/event_id");
                Ok(ProviderDelivery::Event {
                    event,
                    supported: true,
                    delivery_id: (!id.is_empty()).then(|| id.chars().take(200).collect()),
                })
            }
            // Form-encoded deliveries, after `slack_form`.
            kind @ ("slash_command" | "block_actions" | "view_submission" | "shortcut" | "message_action") => {
                let id = s(payload, "/trigger_id");
                Ok(ProviderDelivery::Event {
                    event: kind.to_string(),
                    supported: true,
                    delivery_id: (!id.is_empty()).then(|| id.chars().take(200).collect()),
                })
            }
            "" => Err("the Slack delivery has no type".into()),
            other => Ok(ProviderDelivery::Event {
                event: other.to_string(),
                supported: false,
                delivery_id: None,
            }),
        },
        "linear" => {
            let kind = s(payload, "/type");
            let action = s(payload, "/action");
            if kind.is_empty() || action.is_empty() {
                return Err("the Linear delivery has no type or action".into());
            }
            let past = match action.as_str() {
                "create" => "created".to_string(),
                "update" => "updated".to_string(),
                "remove" => "removed".to_string(),
                "restore" => "restored".to_string(),
                other => snake(other),
            };
            Ok(ProviderDelivery::Event {
                event: format!("{}_{past}", snake(&kind)),
                supported: true,
                delivery_id: delivery_id(headers, Some("linear-delivery")),
            })
        }
        "jira" => {
            let kind = s(payload, "/webhookEvent");
            if kind.is_empty() {
                return Err("the Jira delivery has no webhookEvent".into());
            }
            let event = kind.strip_prefix("jira:").unwrap_or(&kind).to_string();
            Ok(ProviderDelivery::Event {
                event,
                supported: true,
                delivery_id: delivery_id(headers, Some("x-atlassian-webhook-identifier")),
            })
        }
        other => Err(format!("Forge takes no `{other}` provider events")),
    }
}

/// `IssueLabel` to `issue_label`.
fn snake(s: &str) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// Jira descriptions are either text or Atlassian document format; this keeps the text.
fn adf_text(v: &Value, out: &mut String) {
    match v {
        Value::String(s) => out.push_str(s),
        Value::Object(o) => {
            if let Some(t) = o.get("text").and_then(Value::as_str) {
                out.push_str(t);
            }
            if let Some(c) = o.get("content") {
                adf_text(c, out);
            }
            if matches!(o.get("type").and_then(Value::as_str), Some("paragraph" | "heading")) {
                out.push('\n');
            }
        }
        Value::Array(a) => a.iter().for_each(|x| adf_text(x, out)),
        _ => {}
    }
}

/// The idempotency key: the value of `header`, when the delivery carries it.
pub fn delivery_id(headers: &HeaderMap, header: Option<&str>) -> Option<String> {
    let v = headers.get(header?)?.to_str().ok()?.trim();
    (!v.is_empty()).then(|| v.chars().take(200).collect())
}

// ---- events --------------------------------------------------------------------------------

/// Maps a GitHub delivery to a Forge event name: `X-GitHub-Event` plus the payload's `action`.
/// Events Forge does not dispatch yet keep GitHub's own names, as `issues.closed`.
pub fn github_event(header: &str, payload: &Value) -> (String, bool) {
    let action = payload.get("action").and_then(Value::as_str);
    match (header, action) {
        ("issues", Some("labeled")) => ("issue_labeled".into(), true),
        ("issues", Some("opened")) => ("issue_created".into(), true),
        ("issues", Some("closed")) => ("issue_closed".into(), true),
        ("issues", Some("edited")) => ("issue_updated".into(), true),
        ("issues", Some("reopened")) => ("issue_reopened".into(), true),
        ("pull_request", Some("opened")) => ("pull_request_opened".into(), true),
        ("pull_request", Some("merged")) => ("pull_request_merged".into(), true),
        ("pull_request", Some("closed"))
            if payload.pointer("/pull_request/merged") == Some(&json!(true))
                || payload
                    .pointer("/pull_request/merged_at")
                    .is_some_and(|at| at.is_string()) =>
        {
            ("pull_request_merged".into(), true)
        }
        ("pull_request", Some("closed")) => ("pull_request_closed".into(), true),
        ("push", None) => ("push".into(), true),
        (h, Some(a)) => (format!("{h}.{a}"), false),
        (h, None) => (h.to_string(), false),
    }
}

fn truncate(s: &str, max: usize) -> String {
    crate::runs::truncate(s, max)
}

/// What a delivery says, as filters and materials see it.
pub struct Event<'a> {
    pub provider: &'a str,
    pub event: &'a str,
    /// The webhook's name, for `provider: webhook`.
    pub webhook: Option<&'a str>,
    pub payload: &'a Value,
}

impl Event<'_> {
    /// The event's title, where the provider has one.
    pub fn title(&self) -> Option<String> {
        let p = self.payload;
        if self.provider == "slack" {
            // A Slack message has no title; its first line stands in.
            let text = p.pointer("/event/text").and_then(Value::as_str)?;
            let first = text.lines().next().unwrap_or("").trim();
            return (!first.is_empty()).then(|| truncate(first, 200));
        }
        let paths: &[&str] = match self.provider {
            "github" => &["/issue/title", "/pull_request/title"],
            "gitlab" => &["/object_attributes/title", "/merge_request/title", "/issue/title"],
            "linear" => &["/data/title"],
            "jira" => &["/issue/fields/summary"],
            _ => &[
                "/data/issue/title",
                "/data/event/title",
                "/data/error/title",
                "/data/metric_alert/title",
                "/title",
                "/message",
            ],
        };
        paths
            .iter()
            .find_map(|ptr| p.pointer(ptr).and_then(Value::as_str))
            .map(|t| truncate(t, 1000))
    }

    /// The event's body: the issue text for GitHub; the payload itself for a custom webhook,
    /// whose shape Forge does not know.
    pub fn body(&self) -> String {
        let text = |ptr: &str| {
            self.payload
                .pointer(ptr)
                .and_then(Value::as_str)
                .map(|b| truncate(b, MAX_MATERIAL))
                .unwrap_or_default()
        };
        match self.provider {
            "github" if self.event == "push" => truncate(&self.payload.to_string(), MAX_MATERIAL),
            "github" if self.event.starts_with("pull_request_") => text("/pull_request/body"),
            "github" => text("/issue/body"),
            "gitlab" => match self.payload.pointer("/object_attributes/note") {
                Some(_) => text("/object_attributes/note"),
                None => text("/object_attributes/description"),
            },
            "slack" => text("/event/text"),
            "linear" => match self.payload.pointer("/data/description") {
                Some(_) => text("/data/description"),
                None => text("/data/body"),
            },
            "jira" => {
                let mut out = String::new();
                if let Some(d) = self.payload.pointer("/issue/fields/description") {
                    adf_text(d, &mut out);
                }
                if let Some(c) = self.payload.pointer("/comment/body") {
                    if !out.is_empty() {
                        out.push_str("\n\n");
                    }
                    adf_text(c, &mut out);
                }
                truncate(out.trim(), MAX_MATERIAL)
            }
            _ => truncate(
                &serde_json::to_string_pretty(self.payload).unwrap_or_default(),
                MAX_MATERIAL,
            ),
        }
    }

    fn url(&self) -> Option<String> {
        let p = self.payload;
        match self.provider {
            "linear" => p
                .pointer("/url")
                .or_else(|| p.pointer("/data/url"))
                .and_then(Value::as_str)
                .map(str::to_string),
            // `self` is the REST URL; the browse URL is on the same site.
            "jira" => {
                let api = p.pointer("/issue/self").and_then(Value::as_str)?;
                let key = p.pointer("/issue/key").and_then(Value::as_str)?;
                let site = api.find("/rest/").map(|i| &api[..i])?;
                Some(format!("{site}/browse/{key}"))
            }
            "github" => p
                .pointer("/issue/html_url")
                .or_else(|| p.pointer("/pull_request/html_url"))
                .or_else(|| p.get("compare"))
                .and_then(Value::as_str)
                .map(str::to_string),
            "slack" => None,
            "gitlab" => p
                .pointer("/object_attributes/url")
                .and_then(Value::as_str)
                .map(str::to_string),
            _ => p
                .pointer("/issue/html_url")
                .or_else(|| p.pointer("/data/issue/web_url"))
                .and_then(Value::as_str)
                .map(str::to_string),
        }
    }

    /// The values a filter key compares against. `None` when the key does not apply to this
    /// event.
    fn facts(&self, key: &str) -> Option<Vec<Value>> {
        let p = self.payload;
        let s = |ptr: &str| p.pointer(ptr).cloned().into_iter().collect::<Vec<_>>();
        let logins = |ptr: &str| -> Vec<Value> {
            p.pointer(ptr)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|u| u.get("login").cloned())
                .collect()
        };
        match (self.provider, self.event, key) {
            ("github", _, "repos") => Some(s("/repository/full_name")),
            ("github", "issue_labeled", "labels") => Some(s("/label/name")),
            ("github", "push", "branches") => Some(
                p["ref"]
                    .as_str()
                    .and_then(|r| r.strip_prefix("refs/heads/"))
                    .map(|r| json!(r))
                    .into_iter()
                    .collect(),
            ),
            ("github", _, "base_branches") if self.event.starts_with("pull_request_") => {
                Some(s("/pull_request/base/ref"))
            }
            ("github", _, "pr_numbers") if self.event.starts_with("pull_request_") => Some(s("/pull_request/number")),
            ("github", event, _) if event.starts_with("issue_") || event.starts_with("pull_request_") => {
                let subject = if event.starts_with("issue_") {
                    "issue"
                } else {
                    "pull_request"
                };
                match key {
                    "labels" => Some(
                        p[subject]["labels"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|label| label.get("name").cloned())
                            .collect(),
                    ),
                    "authors" => Some(s(&format!("/{subject}/user/login"))),
                    "assignees" => Some(logins(&format!("/{subject}/assignees"))),
                    "states" => Some(s(&format!("/{subject}/state"))),
                    _ => None,
                }
            }
            ("webhook", _, "webhook") => Some(self.webhook.map(|w| json!(w)).into_iter().collect()),
            // Slack: the channel is the message's or, for a reaction, the item's.
            ("gitlab", _, "repos") => Some(s("/project/path_with_namespace")),
            ("gitlab", "push", "actions") => None,
            ("gitlab", _, "actions") => Some(s("/object_attributes/action")),
            ("gitlab", "push", "branches") => Some(
                p.pointer("/ref")
                    .and_then(Value::as_str)
                    .and_then(|r| r.strip_prefix("refs/heads/"))
                    .map(|b| json!(b))
                    .into_iter()
                    .collect(),
            ),
            ("gitlab", e, "branches") if e.starts_with("merge_request") => Some(s("/object_attributes/source_branch")),
            ("gitlab", e, "base_branches") if e.starts_with("merge_request") => {
                Some(s("/object_attributes/target_branch"))
            }
            ("slack", _, "channel_ids" | "channels") => Some(
                s("/event/channel")
                    .into_iter()
                    .chain(s("/event/item/channel"))
                    .collect(),
            ),
            ("slack", _, "user_ids") => Some(s("/event/user")),
            ("slack", "slash_command", "commands") => Some(s("/event/command")),
            ("slack", _, "emojis") => Some(s("/event/reaction")),
            ("slack", _, "item_user_ids") => Some(s("/event/item_user")),
            // Linear: the payload's `data` is the issue, or a comment with its `issue`.
            ("linear", _, "team_ids") => Some(
                s("/data/teamId")
                    .into_iter()
                    .chain(s("/data/team/id"))
                    .chain(s("/data/issue/teamId"))
                    .collect(),
            ),
            ("linear", _, "teams") => Some(
                s("/data/team/key")
                    .into_iter()
                    .chain(s("/data/team/name"))
                    .chain(s("/data/issue/team/key"))
                    .collect(),
            ),
            ("linear", _, "project_ids") => {
                Some(s("/data/projectId").into_iter().chain(s("/data/project/id")).collect())
            }
            ("linear", _, "labels") => Some(
                p.pointer("/data/labels")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|l| l.get("name").cloned())
                    .collect(),
            ),
            ("linear", _, "state_ids") => Some(s("/data/stateId").into_iter().chain(s("/data/state/id")).collect()),
            ("linear", _, "assignee_ids") => Some(
                s("/data/assigneeId")
                    .into_iter()
                    .chain(s("/data/assignee/id"))
                    .collect(),
            ),
            ("linear", _, "creator_ids") => Some(
                s("/data/creatorId")
                    .into_iter()
                    .chain(s("/data/userId"))
                    .chain(s("/actor/id"))
                    .collect(),
            ),
            ("linear", _, "issue_ids") => Some(
                s("/data/issueId")
                    .into_iter()
                    .chain(s("/data/issue/id"))
                    .chain(if p.get("type").and_then(Value::as_str) == Some("Issue") {
                        s("/data/id")
                    } else {
                        Vec::new()
                    })
                    .collect(),
            ),
            ("jira", _, "project_keys") => Some(s("/issue/fields/project/key")),
            ("jira", _, "labels") => Some(
                p.pointer("/issue/fields/labels")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default(),
            ),
            ("jira", _, "status_ids") => Some(s("/issue/fields/status/id")),
            _ => None,
        }
    }

    fn sender_is_bot(&self) -> bool {
        let p = self.payload;
        p.pointer("/sender/type").and_then(Value::as_str) == Some("Bot")
            || p.pointer("/sender/login")
                .and_then(Value::as_str)
                .is_some_and(|l| l.ends_with("[bot]"))
    }

    fn text(&self) -> String {
        format!("{}\n{}", self.title().unwrap_or_default(), self.body())
    }
}

/// The values a filter entry accepts: a scalar, a list, or `{ in: [...] }`.
fn wanted(v: &Value) -> Option<Vec<Value>> {
    match v {
        Value::Array(a) => Some(a.clone()),
        Value::Object(o) if o.len() == 1 => o.get("in").and_then(Value::as_array).cloned(),
        Value::Object(_) => None,
        other => Some(vec![other.clone()]),
    }
}

fn same(a: &Value, b: &Value, fold_case: bool) -> bool {
    match (a, b) {
        (Value::String(x), Value::String(y)) if fold_case => x.eq_ignore_ascii_case(y),
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        _ => a == b,
    }
}

/// One filter key's result.
fn check(event: &Event, key: &str, expected: &Value) -> Result<Option<Value>, String> {
    if key.starts_with("x-") {
        return Ok(None);
    }
    match (event.provider, key) {
        ("github", "skip_bots") => {
            let skip = expected.as_bool().ok_or("skip_bots takes true or false")?;
            if skip && event.sender_is_bot() {
                return Err("the sender is a bot".into());
            }
            return Ok(None);
        }
        ("jira", "jql") => {
            return Err("Forge does not evaluate jql; use project_keys, labels and status_ids".into());
        }
        ("linear", "mentioned_user_ids") => {
            return Err(
                "Linear's webhook payload does not list mentions, so Forge cannot filter on mentioned_user_ids".into(),
            );
        }
        ("github" | "gitlab" | "slack" | "linear" | "jira", "keywords") => {
            let words = wanted(expected).ok_or("keywords takes a word or a list of words")?;
            let text = event.text().to_lowercase();
            let hit = words
                .iter()
                .filter_map(Value::as_str)
                .find(|w| text.contains(&w.to_lowercase()));
            return match hit {
                Some(w) => Ok(Some(json!(w))),
                None => Err("no keyword is in the title or body".into()),
            };
        }
        ("github", "mentioned") => {
            let users = wanted(expected).ok_or("mentioned takes a login or a list of logins")?;
            let body = event.body().to_lowercase();
            let hit = users
                .iter()
                .filter_map(Value::as_str)
                .find(|u| body.contains(&format!("@{}", u.trim_start_matches('@').to_lowercase())));
            return match hit {
                Some(u) => Ok(Some(json!(u))),
                None => Err("nobody listed is mentioned".into()),
            };
        }
        ("webhook", "payload") => {
            let paths = expected
                .as_object()
                .ok_or("payload takes a mapping of dotted paths to values")?;
            let mut matched = Map::new();
            for (path, exp) in paths {
                let ptr: String = path
                    .split('.')
                    .map(|seg| format!("/{}", seg.replace('~', "~0").replace('/', "~1")))
                    .collect();
                let actual = event.payload.pointer(&ptr).cloned().unwrap_or(Value::Null);
                let want =
                    wanted(exp).ok_or_else(|| format!("payload.{path} takes a value, a list, or {{in: [...]}}"))?;
                if !want.iter().any(|w| same(w, &actual, false)) {
                    return Err(format!("payload.{path} is {actual}"));
                }
                matched.insert(path.clone(), actual);
            }
            return Ok(Some(Value::Object(matched)));
        }
        _ => {}
    }
    let Some(facts) = event.facts(key) else {
        return Err(format!(
            "Forge does not filter `{}` {} events on `{key}`",
            event.provider, event.event
        ));
    };
    let want = wanted(expected).ok_or_else(|| format!("{key} takes a value, a list, or {{in: [...]}}"))?;
    // Logins, labels and keys compare without case; webhook payload values compare exactly.
    let fold = event.provider != "webhook";
    match facts.iter().find(|f| want.iter().any(|w| same(w, f, fold))) {
        Some(hit) => Ok(Some(hit.clone())),
        None => Err(format!(
            "{key} is {}",
            if facts.is_empty() {
                "absent".to_string()
            } else {
                Value::Array(facts).to_string()
            }
        )),
    }
}

/// Whether `filter` matches `event`. Keys combine with AND; a missing key is a wildcard.
/// Returns the matched values by key, or why it did not match.
pub fn filter_matches(event: &Event, filter: Option<&Map<String, Value>>) -> Result<Map<String, Value>, String> {
    let mut matched = Map::new();
    for (key, expected) in filter.into_iter().flatten() {
        if let Some(v) = check(event, key, expected)? {
            matched.insert(key.clone(), v);
        }
    }
    Ok(matched)
}

/// One automation's verdict on a delivery.
#[derive(Debug, Clone)]
pub struct Verdict {
    pub automation: String,
    /// The index of the trigger that matched, or of the last one that was tried.
    pub trigger: Option<usize>,
    pub matched: bool,
    pub enabled: bool,
    pub detail: String,
    pub fields: Map<String, Value>,
}

impl Verdict {
    pub fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("automation".into(), json!(self.automation));
        if let Some(t) = self.trigger {
            m.insert("trigger".into(), json!(t));
        }
        m.insert("matched".into(), json!(self.matched));
        m.insert("enabled".into(), json!(self.enabled));
        m.insert("detail".into(), json!(self.detail));
        if !self.fields.is_empty() {
            m.insert("fields".into(), Value::Object(self.fields.clone()));
        }
        Value::Object(m)
    }
}

/// Every automation's verdict, in file order. `automations` is `(id, frontmatter)`.
pub fn verdicts(event: &Event, automations: &[(String, Value)]) -> Vec<Verdict> {
    let mut out = Vec::new();
    for (id, front) in automations {
        let enabled = front.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        let mut v = Verdict {
            automation: id.clone(),
            trigger: None,
            matched: false,
            enabled,
            detail: format!("no trigger is {} {}", event.provider, event.event),
            fields: Map::new(),
        };
        let triggers = front
            .get("triggers")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for (i, tr) in triggers.iter().enumerate() {
            if tr.get("provider").and_then(Value::as_str) != Some(event.provider)
                || tr.get("event").and_then(Value::as_str) != Some(event.event)
            {
                continue;
            }
            v.trigger = Some(i);
            match filter_matches(event, tr.get("filter").and_then(Value::as_object)) {
                Ok(fields) => {
                    v.matched = true;
                    v.fields = fields;
                    v.detail = if enabled {
                        "the filter matched".into()
                    } else {
                        "the filter matched, but the automation is disabled".into()
                    };
                    break;
                }
                Err(why) => v.detail = format!("the filter did not match: {why}"),
            }
        }
        // Only automations with a trigger for this provider are worth listing.
        if v.trigger.is_some() {
            out.push(v);
        }
    }
    out
}

/// `materials.delivery` for a run that `verdict` opened.
pub fn materials(event: &Event, delivery_id: Option<&str>, verdict: &Verdict) -> Value {
    let mut m = Map::new();
    m.insert("provider".into(), json!(event.provider));
    m.insert("event".into(), json!(event.event));
    if let Some(w) = event.webhook {
        m.insert("webhook".into(), json!(w));
    }
    if let Some(d) = delivery_id {
        m.insert("deliveryId".into(), json!(d));
    }
    if let Some(t) = event.title() {
        m.insert("title".into(), json!(t));
    }
    if let Some(u) = event.url() {
        m.insert("url".into(), json!(u));
    }
    m.insert("body".into(), json!(event.body()));
    m.insert("matched".into(), Value::Object(verdict.fields.clone()));
    Value::Object(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn hmac_matches_rfc_4231() {
        // Test case 2.
        let mac = hmac_sha256(b"Jefe", b"what do ya want for nothing?");
        assert_eq!(
            hex(&mac),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        // Test case 6: a key longer than the block.
        let mac = hmac_sha256(&[0xaa; 131], b"Test Using Larger Than Block-Size Key - Hash Key First");
        assert_eq!(
            hex(&mac),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
    }

    fn inc<'a>(h: &'a HeaderMap, body: &'a [u8], now: i64) -> Incoming<'a> {
        Incoming {
            headers: h,
            query: None,
            body,
            now,
        }
    }

    #[test]
    fn github_and_sentry_signatures() {
        let body = br#"{"a":1}"#;
        let mut h = HeaderMap::new();
        let sig = format!("sha256={}", hex(&hmac_sha256(b"s3cret", body)));
        h.insert("x-hub-signature-256", HeaderValue::from_str(&sig).unwrap());
        assert_eq!(check_signature("github", "s3cret", &inc(&h, body, 0)), Ok(()));
        assert!(matches!(
            check_signature("github", "other", &inc(&h, body, 0)),
            Err(Refused::Credential(_))
        ));

        let mut h = HeaderMap::new();
        h.insert(
            "sentry-hook-signature",
            HeaderValue::from_str(&hex(&hmac_sha256(b"k", body))).unwrap(),
        );
        h.insert("sentry-hook-timestamp", HeaderValue::from_static("1000"));
        assert_eq!(check_signature("sentry", "k", &inc(&h, body, 1100)), Ok(()));
        assert!(check_signature("sentry", "k", &inc(&h, body, 1000 + 301)).is_err());
    }

    #[test]
    fn stripe_and_standard_webhooks() {
        let body = b"{}";
        let mut h = HeaderMap::new();
        let sig = hex(&hmac_sha256(b"k", b"500.{}"));
        h.insert(
            "stripe-signature",
            HeaderValue::from_str(&format!("t=500,v1={sig}")).unwrap(),
        );
        assert_eq!(check_signature("stripe", "k", &inc(&h, body, 600)), Ok(()));
        assert!(check_signature("stripe", "k", &inc(&h, body, 900)).is_err());

        let b64 = base64::engine::general_purpose::STANDARD;
        let key = b"0123456789abcdef";
        let secret = format!("whsec_{}", b64.encode(key));
        let mac = hmac_sha256(key, b"msg_1.500.{}");
        let mut h = HeaderMap::new();
        h.insert("webhook-id", HeaderValue::from_static("msg_1"));
        h.insert("webhook-timestamp", HeaderValue::from_static("500"));
        h.insert(
            "webhook-signature",
            HeaderValue::from_str(&format!("v1,bm9wZQ== v1,{}", b64.encode(mac))).unwrap(),
        );
        assert_eq!(
            check_signature("standard-webhooks", &secret, &inc(&h, body, 500)),
            Ok(())
        );
        assert!(matches!(
            check_signature("vercel", "k", &inc(&h, body, 500)),
            Err(Refused::Setup(_))
        ));
    }

    #[test]
    fn tokens_in_header_and_url() {
        let doc = json!({ "secretName": "S", "authMode": "url-token" });
        let h = HeaderMap::new();
        let mut i = inc(&h, b"{}", 0);
        i.query = Some("a=1&token=p%40ss");
        assert_eq!(check_webhook(&doc, Some("p@ss"), &i), Ok(()));
        i.query = Some("token=nope");
        assert!(check_webhook(&doc, Some("p@ss"), &i).is_err());
        assert!(matches!(check_webhook(&doc, None, &i), Err(Refused::Setup(_))));

        let doc = json!({ "secretName": "S" });
        let mut h = HeaderMap::new();
        h.insert("authorization", HeaderValue::from_static("Bearer t0k"));
        assert_eq!(check_webhook(&doc, Some("t0k"), &inc(&h, b"{}", 0)), Ok(()));
        assert!(check_webhook(&doc, Some("t0kx"), &inc(&h, b"{}", 0)).is_err());
    }

    fn labeled() -> Value {
        json!({
            "action": "labeled",
            "label": { "name": "Forge" },
            "repository": { "full_name": "acme/widgets" },
            "issue": {
                "title": "Crash on save",
                "body": "Steps: click save. cc @alice",
                "state": "open",
                "user": { "login": "bob" },
                "assignees": [{ "login": "carol" }],
                "html_url": "https://github.com/acme/widgets/issues/7"
            },
            "sender": { "login": "bob", "type": "User" }
        })
    }

    #[test]
    fn github_filters() {
        let p = labeled();
        let (name, known) = github_event("issues", &p);
        assert_eq!((name.as_str(), known), ("issue_labeled", true));
        let e = Event {
            provider: "github",
            event: "issue_labeled",
            webhook: None,
            payload: &p,
        };
        let f = |v: Value| filter_matches(&e, v.as_object());
        assert!(f(json!({})).is_ok());
        assert!(f(json!({ "labels": { "in": ["forge", "bug"] }, "repos": "acme/widgets" })).is_ok());
        assert!(f(json!({ "labels": ["bug"] })).is_err());
        assert!(f(json!({ "assignees": "carol", "authors": ["bob"], "skip_bots": true })).is_ok());
        assert!(f(json!({ "keywords": ["save"], "mentioned": "alice" })).is_ok());
        assert!(f(json!({ "base_branches": ["main"] })).is_err());
        let m = f(json!({ "labels": "forge" })).unwrap();
        assert_eq!(m["labels"], json!("Forge"));
    }

    #[test]
    fn webhook_filters_and_materials() {
        let p = json!({ "action": "created", "data": { "issue": { "title": "TypeError", "level": "error" } } });
        let e = Event {
            provider: "webhook",
            event: "received",
            webhook: Some("sentry"),
            payload: &p,
        };
        assert!(filter_matches(&e, json!({ "webhook": "sentry" }).as_object()).is_ok());
        assert!(filter_matches(&e, json!({ "webhook": "pagerduty" }).as_object()).is_err());
        assert!(
            filter_matches(
                &e,
                json!({ "payload": { "data.issue.level": { "in": ["error", "fatal"] } } }).as_object()
            )
            .is_ok()
        );
        assert!(filter_matches(&e, json!({ "payload": { "action": "resolved" } }).as_object()).is_err());
        let autos = vec![
            (
                "a".to_string(),
                json!({ "triggers": [{ "provider": "webhook", "event": "received", "filter": { "webhook": "sentry" } }] }),
            ),
            (
                "b".to_string(),
                json!({ "triggers": [{ "provider": "github", "event": "issue_labeled" }] }),
            ),
            (
                "c".to_string(),
                json!({ "enabled": false, "triggers": [{ "provider": "webhook", "event": "received" }] }),
            ),
        ];
        let v = verdicts(&e, &autos);
        assert_eq!(v.len(), 2);
        assert!(v[0].matched && v[0].enabled);
        assert!(v[1].matched && !v[1].enabled);
        let m = materials(&e, Some("d1"), &v[0]);
        assert_eq!(m["title"], "TypeError");
        assert!(m["body"].as_str().unwrap().contains("\"level\""));
    }
}
