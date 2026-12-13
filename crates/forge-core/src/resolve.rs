//! Inheritance for one worker (spec §4): `workerDefaults`, then the worker file.
//!
//! - Omitted `model`, `runner` and `harness.type` inherit, and so does `null` on those fields.
//! - A worker's `model` replaces an inherited harness block and selects the `default` executor.
//! - `harness.model: null` inherits; an empty string defers to the harness's own default.
//! - `null` or an empty string on `harness.reasoningLevel`, and `null` on `harness.auth`, clear the
//!   inherited value.
//! - A declared `secrets` list or `mcpServers` map replaces the parent.
//! - `networkPolicy` inherits from the factory root, then the worker.
//! - Root `secrets` is the allowlist: a name outside it is never sent.

use serde_json::{Map, Value};

/// The executor row for the `model` shorthand.
pub const DEFAULT_EXECUTOR: &str = "default";

/// The model API hosts Forge knows for a harness type, used when `x-forge.modelHosts` in
/// `factory.yaml` names none for it.
const KNOWN_MODEL_HOSTS: &[(&str, &[&str])] = &[
    ("claude-code", &["api.anthropic.com"]),
    ("codex", &["api.openai.com"]),
    ("gemini", &["generativelanguage.googleapis.com"]),
];

/// The hosts a session on `executor` must reach to call its model: `x-forge.modelHosts.<executor>`
/// in `factory.yaml`, else the hosts Forge knows for that harness type. They are platform egress:
/// a `networkPolicy` that allows no other host, `{}` included, still allows these, and only
/// `deniedHosts` can refuse them.
pub fn model_hosts(factory: &Value, executor: &str) -> Vec<String> {
    if let Some(list) = factory
        .pointer("/x-forge/modelHosts")
        .and_then(|m| m.get(executor))
        .and_then(Value::as_array)
    {
        return list
            .iter()
            .filter_map(Value::as_str)
            .map(|h| h.trim().to_ascii_lowercase())
            .filter(|h| !h.is_empty())
            .collect();
    }
    KNOWN_MODEL_HOSTS
        .iter()
        .find(|(k, _)| *k == executor)
        .map(|(_, hosts)| hosts.iter().map(|h| h.to_string()).collect())
        .unwrap_or_default()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Harness {
    pub kind: String,
    /// Empty means the harness's own default.
    pub model: String,
    pub reasoning_level: Option<String>,
    pub auth: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Agent {
    /// The `model` shorthand, run by the `default` executor.
    Model(String),
    Harness(Harness),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
    pub worker: String,
    pub agent: Agent,
    pub runner: Option<String>,
    /// Secret names the session receives, in declaration order, filtered by the root allowlist.
    pub secrets: Vec<String>,
    pub mcp_servers: Map<String, Value>,
    pub network_policy: Option<Value>,
    pub required_repos: Vec<Value>,
}

impl Resolved {
    /// The `executors` row this worker uses.
    pub fn executor(&self) -> &str {
        match &self.agent {
            Agent::Model(_) => DEFAULT_EXECUTOR,
            Agent::Harness(h) => &h.kind,
        }
    }

    pub fn model(&self) -> &str {
        match &self.agent {
            Agent::Model(m) => m,
            Agent::Harness(h) => &h.model,
        }
    }

    pub fn reasoning_level(&self) -> &str {
        match &self.agent {
            Agent::Harness(Harness {
                reasoning_level: Some(r),
                ..
            }) => r,
            _ => "",
        }
    }
}

/// A partly resolved harness: the type may still be missing below a `model` default.
#[derive(Debug, Clone, Default)]
struct Partial {
    kind: Option<String>,
    model: String,
    reasoning_level: Option<String>,
    auth: Option<Value>,
}

fn non_empty(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
}

/// Applies a harness block (`workerDefaults.harness` or a worker's sparse override) to `base`.
fn apply_harness(base: &mut Partial, h: &Map<String, Value>) {
    if let Some(t) = non_empty(h.get("type")) {
        base.kind = Some(t);
    }
    if let Some(Value::String(m)) = h.get("model") {
        base.model = m.clone();
    }
    match h.get("reasoningLevel") {
        Some(Value::String(r)) if !r.trim().is_empty() => base.reasoning_level = Some(r.clone()),
        Some(Value::String(_)) | Some(Value::Null) => base.reasoning_level = None,
        _ => {}
    }
    match h.get("auth") {
        Some(Value::Null) => base.auth = None,
        Some(v @ Value::Object(_)) => base.auth = Some(v.clone()),
        _ => {}
    }
}

/// Resolves `worker` against `factory`. `front` is the worker's frontmatter.
pub fn resolve(factory: &Value, worker: &str, front: &Value) -> Result<Resolved, String> {
    let empty = Map::new();
    let defaults = factory
        .get("workerDefaults")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let front = front.as_object().unwrap_or(&empty);

    // The agent: a model shorthand or a harness.
    let mut model: Option<String> = non_empty(defaults.get("model"));
    let mut harness: Option<Partial> = None;
    if model.is_none()
        && let Some(h) = defaults.get("harness").and_then(Value::as_object)
    {
        let mut p = Partial::default();
        apply_harness(&mut p, h);
        harness = Some(p);
    }
    if let Some(m) = non_empty(front.get("model")) {
        model = Some(m);
        harness = None;
    } else if let Some(h) = front.get("harness").and_then(Value::as_object) {
        let mut p = harness.take().unwrap_or_else(|| Partial {
            model: model.clone().unwrap_or_default(),
            ..Partial::default()
        });
        apply_harness(&mut p, h);
        harness = Some(p);
        model = None;
    }
    let agent = match (model, harness) {
        (_, Some(p)) => Agent::Harness(Harness {
            kind: p
                .kind
                .ok_or_else(|| format!("worker `{worker}` sets a harness but no harness type resolves"))?,
            model: p.model,
            reasoning_level: p.reasoning_level,
            auth: p.auth,
        }),
        (Some(m), None) => Agent::Model(m),
        (None, None) => return Err(format!("worker `{worker}` has no model or harness to inherit")),
    };

    let runner = match front.get("runner") {
        Some(Value::String(r)) if !r.trim().is_empty() => Some(r.clone()),
        _ => non_empty(defaults.get("runner")),
    };

    let mut secrets: Vec<String> = front
        .get("secrets")
        .or_else(|| defaults.get("secrets"))
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    // A harness that reads its credentials from a secret needs that secret.
    if let Agent::Harness(Harness { auth: Some(auth), .. }) = &agent
        && auth.get("source").and_then(Value::as_str) == Some("secret")
        && let Some(name) = auth.get("secretName").and_then(Value::as_str)
        && !secrets.iter().any(|s| s == name)
    {
        secrets.push(name.to_string());
    }
    let allowlist: Vec<&str> = factory
        .get("secrets")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    secrets.retain(|s| allowlist.contains(&s.as_str()));
    let mut seen = std::collections::HashSet::new();
    secrets.retain(|s| seen.insert(s.clone()));

    let mcp_servers = front
        .get("mcpServers")
        .or_else(|| defaults.get("mcpServers"))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();

    let network_policy = match front.get("networkPolicy") {
        Some(v @ Value::Object(_)) => Some(v.clone()),
        _ => factory.get("networkPolicy").filter(|v| v.is_object()).cloned(),
    };

    let required_repos = front
        .get("requiredRepos")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    Ok(Resolved {
        worker: worker.to_string(),
        agent,
        runner,
        secrets,
        mcp_servers,
        network_policy,
        required_repos,
    })
}

/// Layers an automation's per-run overrides (spec §5.4) over its target worker: `workerDefaults`,
/// then the worker, then the automation. A sparse `harness` is applied over the worker's agent,
/// then a `model` swaps only the model and keeps the harness type, reasoning level and auth; `runner` replaces; `secrets` and `mcpServers` replace; the
/// automation's `requiredRepos` are added to the worker's.
pub fn apply_automation(factory: &Value, mut r: Resolved, auto: &Value) -> Result<Resolved, String> {
    let empty = Map::new();
    let auto = auto.as_object().unwrap_or(&empty);
    if let Some(h) = auto.get("harness").and_then(Value::as_object) {
        let mut p = match &r.agent {
            Agent::Model(m) => Partial {
                model: m.clone(),
                ..Partial::default()
            },
            Agent::Harness(h) => Partial {
                kind: Some(h.kind.clone()),
                model: h.model.clone(),
                reasoning_level: h.reasoning_level.clone(),
                auth: h.auth.clone(),
            },
        };
        apply_harness(&mut p, h);
        r.agent = Agent::Harness(Harness {
            kind: p.kind.ok_or_else(|| {
                format!(
                    "the automation for worker `{}` sets a harness but no harness type resolves",
                    r.worker
                )
            })?,
            model: p.model,
            reasoning_level: p.reasoning_level,
            auth: p.auth,
        });
    }
    if let Some(m) = non_empty(auto.get("model")) {
        match &mut r.agent {
            Agent::Model(old) => *old = m,
            Agent::Harness(h) => h.model = m,
        }
    }
    if let Some(runner) = non_empty(auto.get("runner")) {
        r.runner = Some(runner);
    }
    if let Some(list) = auto.get("secrets").and_then(Value::as_array) {
        r.secrets = list.iter().filter_map(Value::as_str).map(str::to_string).collect();
    }
    if let Agent::Harness(Harness { auth: Some(auth), .. }) = &r.agent
        && auth.get("source").and_then(Value::as_str) == Some("secret")
        && let Some(name) = auth.get("secretName").and_then(Value::as_str)
        && !r.secrets.iter().any(|s| s == name)
    {
        r.secrets.push(name.to_string());
    }
    let allowlist: Vec<&str> = factory
        .get("secrets")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    r.secrets.retain(|s| allowlist.contains(&s.as_str()));
    let mut seen = std::collections::HashSet::new();
    r.secrets.retain(|s| seen.insert(s.clone()));
    if let Some(m) = auto.get("mcpServers").and_then(Value::as_object) {
        r.mcp_servers = m.clone();
    }
    if let Some(list) = auto.get("requiredRepos").and_then(Value::as_array) {
        for repo in list {
            if !r.required_repos.contains(repo) {
                r.required_repos.push(repo.clone());
            }
        }
    }
    Ok(r)
}

/// Substitutes `{model}`, `{reasoningLevel}`, `{packet}`, `{result}` and `{workspace}` in each
/// argv element. Paths are relative to the session workspace, which is the agent's working
/// directory. An unset reasoning level becomes an empty string.
pub fn argv(template: &[String], r: &Resolved) -> Vec<String> {
    template
        .iter()
        .map(|a| {
            a.replace("{model}", r.model())
                .replace("{reasoningLevel}", r.reasoning_level())
                .replace("{packet}", PACKET_PATH)
                .replace("{result}", RESULT_PATH)
                .replace("{workspace}", ".")
        })
        .collect()
}

/// Where the runner writes the packet, relative to the workspace.
pub const PACKET_PATH: &str = ".forge/packet.json";
/// Where the runner writes the rendered prompt, relative to the workspace.
pub const PROMPT_PATH: &str = ".forge/prompt.md";
/// Where the agent writes its result, relative to the workspace.
pub const RESULT_PATH: &str = ".forge/result.json";

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn factory(defaults: Value) -> Value {
        json!({
            "secrets": ["A", "B", "KEY"],
            "networkPolicy": { "allowedHosts": ["root.example"] },
            "workerDefaults": defaults,
        })
    }

    #[test]
    fn model_default_and_worker_model() {
        let f = factory(json!({ "model": "m1", "runner": "linux", "secrets": ["A"] }));
        let r = resolve(&f, "w", &json!({})).unwrap();
        assert_eq!(r.agent, Agent::Model("m1".into()));
        assert_eq!(r.executor(), "default");
        assert_eq!(r.runner.as_deref(), Some("linux"));
        assert_eq!(r.secrets, vec!["A"]);
        assert_eq!(r.network_policy, Some(json!({ "allowedHosts": ["root.example"] })));
        let r = resolve(&f, "w", &json!({ "model": null, "runner": null })).unwrap();
        assert_eq!(r.agent, Agent::Model("m1".into()));
        assert_eq!(r.runner.as_deref(), Some("linux"));
        let r = resolve(&f, "w", &json!({ "model": "m2", "secrets": [] })).unwrap();
        assert_eq!(r.agent, Agent::Model("m2".into()));
        assert!(r.secrets.is_empty());
    }

    #[test]
    fn harness_override_is_sparse() {
        let f = factory(json!({
            "harness": {
                "type": "claude-code", "model": "big", "reasoningLevel": "low",
                "auth": { "source": "secret", "secretName": "KEY" }
            },
            "secrets": ["A", "NOT_ALLOWED"],
        }));
        let r = resolve(&f, "w", &json!({ "harness": { "reasoningLevel": "high" } })).unwrap();
        let Agent::Harness(h) = &r.agent else { panic!() };
        assert_eq!((h.kind.as_str(), h.model.as_str()), ("claude-code", "big"));
        assert_eq!(h.reasoning_level.as_deref(), Some("high"));
        assert_eq!(r.executor(), "claude-code");
        // The auth secret is sent; a name outside the root allowlist is not.
        assert_eq!(r.secrets, vec!["A", "KEY"]);

        let r = resolve(
            &f,
            "w",
            &json!({ "harness": { "model": null, "reasoningLevel": null, "auth": null } }),
        )
        .unwrap();
        let Agent::Harness(h) = &r.agent else { panic!() };
        assert_eq!(h.model, "big");
        assert_eq!(h.reasoning_level, None);
        assert_eq!(h.auth, None);
        assert_eq!(r.secrets, vec!["A"]);

        let r = resolve(&f, "w", &json!({ "harness": { "type": "codex", "model": "" } })).unwrap();
        let Agent::Harness(h) = &r.agent else { panic!() };
        assert_eq!((h.kind.as_str(), h.model.as_str()), ("codex", ""));
        assert_eq!(h.reasoning_level.as_deref(), Some("low"));

        // A worker's model replaces the harness block.
        let r = resolve(&f, "w", &json!({ "model": "small" })).unwrap();
        assert_eq!(r.agent, Agent::Model("small".into()));
    }

    #[test]
    fn harness_below_a_model_default_needs_a_type() {
        let f = factory(json!({ "model": "m1" }));
        assert!(resolve(&f, "w", &json!({ "harness": { "reasoningLevel": "high" } })).is_err());
        let r = resolve(&f, "w", &json!({ "harness": { "type": "codex" } })).unwrap();
        let Agent::Harness(h) = &r.agent else { panic!() };
        assert_eq!((h.kind.as_str(), h.model.as_str()), ("codex", "m1"));
    }

    #[test]
    fn maps_replace_and_policy_inherits() {
        let f = factory(json!({ "model": "m", "mcpServers": { "a": { "url": "https://a" } } }));
        let r = resolve(&f, "w", &json!({})).unwrap();
        assert!(r.mcp_servers.contains_key("a"));
        let r = resolve(
            &f,
            "w",
            &json!({ "mcpServers": { "b": { "url": "https://b" } }, "networkPolicy": {} }),
        )
        .unwrap();
        assert!(!r.mcp_servers.contains_key("a") && r.mcp_servers.contains_key("b"));
        assert_eq!(r.network_policy, Some(json!({})));
        let r = resolve(&f, "w", &json!({ "networkPolicy": null })).unwrap();
        assert_eq!(r.network_policy, Some(json!({ "allowedHosts": ["root.example"] })));
    }

    #[test]
    fn automation_layers_over_the_worker() {
        let f = factory(json!({ "harness": { "type": "claude-code", "model": "big" }, "secrets": ["A"] }));
        let w = resolve(&f, "w", &json!({ "runner": "linux" })).unwrap();
        let r = apply_automation(
            &f,
            w.clone(),
            &json!({ "harness": { "reasoningLevel": "high" }, "secrets": ["B", "NOPE"], "requiredRepos": [{ "owner": "o", "name": "n" }] }),
        )
        .unwrap();
        let Agent::Harness(h) = &r.agent else { panic!() };
        assert_eq!(
            (h.kind.as_str(), h.model.as_str(), h.reasoning_level.as_deref()),
            ("claude-code", "big", Some("high"))
        );
        assert_eq!(r.secrets, vec!["B"]);
        assert_eq!(r.runner.as_deref(), Some("linux"));
        assert_eq!(r.required_repos.len(), 1);
        // A plain `model` keeps the worker's harness and swaps only its model.
        let r = apply_automation(&f, w.clone(), &json!({ "model": "m", "runner": "mac" })).unwrap();
        let Agent::Harness(h) = &r.agent else {
            panic!("{:?}", r.agent)
        };
        assert_eq!((h.kind.as_str(), h.model.as_str()), ("claude-code", "m"));
        assert_eq!(r.runner.as_deref(), Some("mac"));
        let plain = factory(json!({ "model": "small" }));
        let w2 = resolve(&plain, "w", &json!({})).unwrap();
        let r = apply_automation(&plain, w2, &json!({ "model": "m" })).unwrap();
        assert_eq!(r.agent, Agent::Model("m".into()));
        assert_eq!(apply_automation(&f, w.clone(), &json!({})).unwrap(), w);
    }

    #[test]
    fn argv_placeholders() {
        let f = factory(json!({ "harness": { "type": "t", "model": "m", "reasoningLevel": "high" } }));
        let r = resolve(&f, "w", &json!({})).unwrap();
        let t: Vec<String> = [
            "agent",
            "--model={model}",
            "--effort",
            "{reasoningLevel}",
            "{packet}",
            "{result}",
            "{workspace}",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(
            argv(&t, &r),
            ["agent", "--model=m", "--effort", "high", PACKET_PATH, RESULT_PATH, "."]
        );
    }
}
