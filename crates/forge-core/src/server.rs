//! `forge serve`: the HTTP API.
//!
//! Routes come from the OpenAPI document. Each operation is dispatched by its `operationId` to a
//! handler in [`handlers`]; an operation with no handler yet answers 501 and echoes its id.

use crate::api_doc::{self, Operation};
use crate::console::{self, Console};
use crate::db::{Db, OperatorToken};
use crate::{
    api_bench, api_factories, api_factory, api_fleet, api_intake, api_runs, factories, git, inspect, runs, scheduler,
    schemas, tokens, validate,
};
use anyhow::{Context, bail};
use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodFilter, MethodRouter, get, post};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::future::Future;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

pub const DEFAULT_LISTEN: &str = "127.0.0.1:8740";

// ---- configuration ------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct Tls {
    pub cert: PathBuf,
    pub key: PathBuf,
}

#[derive(Debug, Clone)]
pub struct Config {
    /// `FORGE_LISTEN`.
    pub listen: SocketAddr,
    /// `FORGE_API`: the base URL clients use, without a trailing slash.
    pub api: String,
    /// Whether `FORGE_API` was set, rather than derived from `listen`.
    pub api_explicit: bool,
    /// `FORGE_DB`.
    pub db: PathBuf,
    /// `FORGE_FACTORY`: the directory registered as the factory `default` on start.
    pub factory: Option<PathBuf>,
    /// `FORGE_TLS_CERT` and `FORGE_TLS_KEY`.
    pub tls: Option<Tls>,
    /// `FORGE_INGRESS_HOSTS`: more `Host` values, answered on the intake routes only.
    pub ingress_hosts: Vec<(String, u16)>,
    /// `FORGE_GITHUB_POLL`: poll GitHub events for declared repositories.
    pub github_poll: bool,
    /// `FORGE_CONSOLE_ORIGINS`: origins of consoles served by other forges that may call this one
    /// from a browser (phase 11). Matched exactly; never a wildcard.
    pub console_origins: Vec<String>,
    /// `FORGE_NAME`: what the fleet calls this forge. Defaults to the host of `FORGE_API`.
    pub name: Option<String>,
}

/// A base URL split into its parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    pub scheme: String,
    pub host: String,
    pub port: u16,
}

impl Origin {
    pub fn parse(url: &str) -> Result<Origin, String> {
        let (scheme, rest) = url.split_once("://").ok_or("expected scheme://host[:port]")?;
        let scheme = scheme.to_ascii_lowercase();
        let default_port = match scheme.as_str() {
            "http" => 80,
            "https" => 443,
            _ => return Err(format!("unsupported scheme `{scheme}`")),
        };
        let authority = rest.strip_suffix('/').unwrap_or(rest);
        if authority.contains(['/', '?', '#', '@']) {
            return Err("FORGE_API must be scheme://host[:port] with no path".into());
        }
        let (host, port) = split_host_port(authority, default_port)?;
        Ok(Origin { scheme, host, port })
    }

    pub fn default_port(&self) -> u16 {
        if self.scheme == "https" { 443 } else { 80 }
    }

    /// As a browser serialises it in an `Origin` header.
    pub fn serialize(&self) -> String {
        if self.port == self.default_port() {
            format!("{}://{}", self.scheme, self.host)
        } else {
            format!("{}://{}:{}", self.scheme, self.host, self.port)
        }
    }
}

/// Whether a host, as [`Origin`] holds it, is a loopback name or address.
pub fn host_is_loopback(host: &str) -> bool {
    host == "localhost" || host == "[::1]" || host.parse::<std::net::Ipv4Addr>().is_ok_and(|ip| ip.is_loopback())
}

/// Splits `host[:port]`, with IPv6 hosts in brackets. Hosts are lower-cased.
fn split_host_port(authority: &str, default_port: u16) -> Result<(String, u16), String> {
    let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
        let (h, after) = rest.split_once(']').ok_or("unclosed `[` in host")?;
        let port = match after.strip_prefix(':') {
            Some(p) => p.parse().map_err(|_| format!("bad port `{p}`"))?,
            None if after.is_empty() => default_port,
            None => return Err(format!("bad host `{authority}`")),
        };
        (format!("[{}]", h.to_ascii_lowercase()), port)
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) => (
                h.to_ascii_lowercase(),
                p.parse().map_err(|_| format!("bad port `{p}`"))?,
            ),
            None => (authority.to_ascii_lowercase(), default_port),
        }
    };
    if host.is_empty() || host == "[]" {
        return Err("empty host".into());
    }
    Ok((host, port))
}

impl Config {
    /// Reads `FORGE_LISTEN`, `FORGE_API`, `FORGE_DB`, `FORGE_FACTORY`, `FORGE_TLS_CERT`,
    /// `FORGE_TLS_KEY`, `FORGE_INGRESS_HOSTS` and `FORGE_GITHUB_POLL`.
    pub fn from_env() -> anyhow::Result<Config> {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        let config = Config::build(
            var("FORGE_LISTEN").as_deref(),
            var("FORGE_API").as_deref(),
            var("FORGE_DB").as_deref(),
            var("FORGE_FACTORY").as_deref(),
            var("FORGE_TLS_CERT").as_deref(),
            var("FORGE_TLS_KEY").as_deref(),
        )?;
        let mut config = config;
        config.name = var("FORGE_NAME").map(|n| n.trim().to_string());
        config.github_poll = match var("FORGE_GITHUB_POLL").as_deref().map(str::trim) {
            Some("on") => true,
            None | Some("off") => false,
            _ => bail!("FORGE_GITHUB_POLL must be on or off"),
        };
        let config = match var("FORGE_INGRESS_HOSTS") {
            Some(list) => config.with_ingress_hosts(&list)?,
            None => config,
        };
        match var("FORGE_CONSOLE_ORIGINS") {
            Some(list) => config.with_console_origins(&list),
            None => Ok(config),
        }
    }

    /// Adds `list`, comma-separated origins such as `https://forge.example.com`, as consoles that
    /// may call this server from another origin. Each must be `scheme://host[:port]` with no path,
    /// and `https` unless its host is loopback.
    pub fn with_console_origins(mut self, list: &str) -> anyhow::Result<Config> {
        for item in list.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            if item == "*" || item.contains('*') {
                bail!("FORGE_CONSOLE_ORIGINS: `{item}`: name each console origin; a wildcard is not allowed");
            }
            let o = Origin::parse(item).map_err(|e| anyhow::anyhow!("FORGE_CONSOLE_ORIGINS: `{item}`: {e}"))?;
            if o.scheme != "https" && !host_is_loopback(&o.host) {
                bail!("FORGE_CONSOLE_ORIGINS: `{item}` must be https unless its host is loopback");
            }
            self.console_origins.push(o.serialize());
        }
        self.console_origins.sort();
        self.console_origins.dedup();
        Ok(self)
    }

    /// Adds `list`, comma-separated `host[:port]` values, as hosts the intake routes answer, for
    /// a webhook sender that reaches this server through another name (a tunnel, an ingress). A
    /// value with no port takes the `FORGE_API` scheme's default port.
    pub fn with_ingress_hosts(mut self, list: &str) -> anyhow::Result<Config> {
        let default_port = self.origin().default_port();
        for item in list.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            if item.contains(['/', '?', '#', '@']) {
                bail!("FORGE_INGRESS_HOSTS: `{item}` must be host[:port], with no scheme or path");
            }
            let hp = split_host_port(item, default_port)
                .map_err(|e| anyhow::anyhow!("FORGE_INGRESS_HOSTS: `{item}`: {e}"))?;
            self.ingress_hosts.push(hp);
        }
        self.ingress_hosts.sort();
        self.ingress_hosts.dedup();
        Ok(self)
    }

    pub fn build(
        listen: Option<&str>,
        api: Option<&str>,
        db: Option<&str>,
        factory: Option<&str>,
        cert: Option<&str>,
        key: Option<&str>,
    ) -> anyhow::Result<Config> {
        let listen: SocketAddr = listen
            .unwrap_or(DEFAULT_LISTEN)
            .parse()
            .context("FORGE_LISTEN must be an address and port, such as 127.0.0.1:8740")?;
        let tls = match (cert, key) {
            (Some(c), Some(k)) => Some(Tls {
                cert: c.into(),
                key: k.into(),
            }),
            (None, None) => None,
            _ => bail!("set both FORGE_TLS_CERT and FORGE_TLS_KEY, or neither"),
        };
        if !listen.ip().is_loopback() {
            if tls.is_none() {
                bail!(
                    "FORGE_LISTEN is {listen}, which is not a loopback address; a non-loopback address requires FORGE_TLS_CERT and FORGE_TLS_KEY"
                );
            }
            if api.is_none() {
                bail!("FORGE_LISTEN is {listen}; set FORGE_API to the https URL clients use to reach this server");
            }
        }
        let scheme = if tls.is_some() { "https" } else { "http" };
        let api_explicit = api.is_some();
        let api = api
            .map(|a| a.trim_end_matches('/').to_string())
            .unwrap_or_else(|| format!("{scheme}://{listen}"));
        let origin = Origin::parse(&api).map_err(|e| anyhow::anyhow!("FORGE_API {api}: {e}"))?;
        if origin.scheme != scheme {
            bail!("FORGE_API is {api}, but the server speaks {scheme}");
        }
        Ok(Config {
            listen,
            api,
            api_explicit,
            db: db.unwrap_or("forge.sqlite").into(),
            factory: factory.map(PathBuf::from),
            tls,
            ingress_hosts: Vec::new(),
            github_poll: false,
            console_origins: Vec::new(),
            name: None,
        })
    }

    /// What the fleet calls this forge: `FORGE_NAME`, else the host of `FORGE_API`.
    pub fn forge_name(&self) -> String {
        self.name.clone().unwrap_or_else(|| self.origin().host)
    }

    pub fn origin(&self) -> Origin {
        Origin::parse(&self.api).expect("checked in Config::build")
    }

    /// `Host` values this server answers: the `FORGE_API` host, and, on a loopback bind with no
    /// explicit `FORGE_API`, its loopback aliases.
    pub fn allowed_hosts(&self) -> Vec<(String, u16)> {
        let o = self.origin();
        let mut hosts = vec![(o.host.clone(), o.port)];
        if !self.api_explicit && self.listen.ip().is_loopback() {
            let port = self.listen.port();
            for h in ["127.0.0.1", "localhost", "[::1]"] {
                hosts.push((h.to_string(), port));
            }
        }
        hosts.sort();
        hosts.dedup();
        hosts
    }

    pub fn allowed_origins(&self) -> Vec<String> {
        let o = self.origin();
        self.allowed_hosts()
            .into_iter()
            .map(|(host, port)| {
                Origin {
                    scheme: o.scheme.clone(),
                    host,
                    port,
                }
                .serialize()
            })
            .collect()
    }
}

// ---- state --------------------------------------------------------------------------------

/// Reads a secret value by name. `forge serve` reads the process environment.
pub type SecretSource = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

pub struct Options {
    /// Allow tokenless local admin access on a loopback listener.
    pub no_auth: bool,
    /// How long a lease lasts without a heartbeat (`FORGE_LEASE_SECONDS`).
    pub lease_seconds: i64,
    pub secrets: SecretSource,
    /// The console served under `/console/`: the embedded export, or `FORGE_CONSOLE_DIR`.
    pub console: Console,
    /// The key that signs session identity tokens (phase 8). `forge serve` keeps it in a file
    /// beside the database; tests use a key held in memory.
    pub oidc: Option<Arc<crate::oidc::Signer>>,
    /// The hash of the token of the runners `forge serve` starts beside itself, made fresh for
    /// each process. It reaches the `host` endpoint of every factory and the `docker` endpoint of
    /// every Linux runner file.
    pub local_runner_hash: Option<String>,
    /// See [`runs::Env::local_login`].
    pub local_login: bool,
    /// The production server uses file-backed definitions and automatic runner placement.
    pub predefined_factory_defaults: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            no_auth: false,
            lease_seconds: 60,
            secrets: Arc::new(|name: &str| std::env::var(name).ok().filter(|v| !v.is_empty())),
            console: Console::embedded(),
            oidc: None,
            local_runner_hash: None,
            local_login: false,
            predefined_factory_defaults: false,
        }
    }
}

/// A token and when it was read.
type CachedToken = (std::time::Instant, Option<String>);

/// Secrets that, unset in the environment, come from a login on this machine: `GITHUB_TOKEN` and
/// `GH_TOKEN` from `gh auth token`. A value is kept for a minute, since the fleet view asks often.
pub fn local_secrets(env: SecretSource) -> SecretSource {
    let cache: Mutex<Option<CachedToken>> = Mutex::default();
    Arc::new(move |name: &str| {
        if let Some(v) = env(name) {
            return Some(v);
        }
        if !matches!(name, "GITHUB_TOKEN" | "GH_TOKEN") {
            return None;
        }
        let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, v)) = c.as_ref()
            && at.elapsed() < std::time::Duration::from_secs(60)
        {
            return v.clone();
        }
        let v = gh_auth_token();
        *c = Some((std::time::Instant::now(), v.clone()));
        v
    })
}

/// The token `gh` is signed in with, or `None` when `gh` is missing or signed out.
fn gh_auth_token() -> Option<String> {
    let gh = std::env::var("FORGE_GH")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "gh".into());
    let out = std::process::Command::new(gh)
        .args(["auth", "token"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    let token = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (out.status.success() && !token.is_empty()).then_some(token)
}

/// Who called. `dispatch` puts it in the request's extensions.
#[derive(Debug, Clone)]
pub enum Caller {
    /// An admin (`factories` is `None`) or an operator bound to `factories`.
    Operator {
        /// The bearer token's hash, or `None` for a tokenless local admin.
        hash: Option<String>,
        factories: Option<Vec<String>>,
    },
    /// A runner token, with the endpoints it is bound to as `(factory, name, provider)`.
    Runner {
        hash: String,
        endpoints: Vec<(String, String, String)>,
    },
    /// Forge's own service credential: the scheduler. It reaches every factory, and only the
    /// operations that declare `serviceCredential`.
    Service,
}

impl Caller {
    pub fn is_admin(&self) -> bool {
        matches!(self, Caller::Operator { factories: None, .. })
    }

    /// Whether an admin or operator token reaches `factory`.
    pub fn sees(&self, factory: &str) -> bool {
        match self {
            Caller::Operator { factories: None, .. } => true,
            Caller::Operator {
                factories: Some(list), ..
            } => list.iter().any(|f| f == factory),
            Caller::Service => true,
            Caller::Runner { .. } => false,
        }
    }
}

/// The factory named in a `/factories/{factory}/...` path. `dispatch` checks that it exists, is
/// not removed, and that the caller reaches it, and puts it in the request's extensions.
#[derive(Debug, Clone)]
pub struct FactoryCtx {
    pub id: String,
    pub root: PathBuf,
    pub enabled: bool,
}

/// A factory's status and "needs a person" items, with when they were computed.
type CachedStatus = (i64, Value, Vec<Value>);

pub struct AppState {
    pub config: Config,
    no_auth: bool,
    /// Active admin and operator tokens. `forge serve` is the only writer of the token table,
    /// and every change reloads this copy.
    operator_tokens: RwLock<Vec<OperatorToken>>,
    hosts: Vec<(String, u16)>,
    origins: Vec<String>,
    /// `/openapi.json` with `servers` pointing at `FORGE_API`.
    openapi_json: String,
    /// The only connection. Every engine call runs in one transaction under this lock.
    db: Mutex<Db>,
    lease_ms: i64,
    secrets: SecretSource,
    /// Added to the wall clock, so tests can expire leases and budgets.
    clock_offset_ms: AtomicI64,
    console: Console,
    /// Held while a spec file is validated and written, so two writes do not interleave.
    factory_write: Mutex<()>,
    /// The service credential, made fresh for each process. Only the scheduler holds it.
    service_token: String,
    service_hash: String,
    /// What the scheduler has fired.
    pub(crate) scheduler: Mutex<scheduler::Timers>,
    /// Signs each session's cloud identity tokens.
    pub oidc: Arc<crate::oidc::Signer>,
    /// Each factory's fleet status and "needs a person" items, with when they were computed.
    status_cache: Mutex<std::collections::HashMap<String, CachedStatus>>,
    /// Deliveries refused before they were stored, newest last.
    refusals: Mutex<std::collections::VecDeque<crate::fleet::Refusal>>,
    /// See [`Options::local_runner_hash`].
    local_runner_hash: Option<String>,
    /// See [`runs::Env::local_login`].
    local_login: bool,
    pub(crate) predefined_factory_defaults: bool,
}

impl AppState {
    pub fn new(config: Config, db: Db) -> anyhow::Result<Arc<AppState>> {
        AppState::with_options(config, db, Options::default())
    }

    pub fn with_options(config: Config, db: Db, opts: Options) -> anyhow::Result<Arc<AppState>> {
        let mut doc = api_doc::document().clone();
        doc["servers"] = json!([{ "url": config.api, "description": "This server (FORGE_API)." }]);
        let operator_tokens = db.active_operator_tokens()?;
        let service_token = tokens::service();
        Ok(Arc::new(AppState {
            hosts: config.allowed_hosts(),
            origins: config.allowed_origins(),
            config,
            no_auth: opts.no_auth,
            operator_tokens: RwLock::new(operator_tokens),
            openapi_json: serde_json::to_string(&doc).unwrap(),
            db: Mutex::new(db),
            lease_ms: opts.lease_seconds.max(1) * 1000,
            secrets: opts.secrets,
            clock_offset_ms: AtomicI64::new(0),
            console: opts.console,
            factory_write: Mutex::new(()),
            service_hash: tokens::hash(&service_token),
            service_token,
            scheduler: Mutex::new(scheduler::Timers::default()),
            oidc: opts.oidc.unwrap_or_else(|| Arc::new(crate::oidc::Signer::ephemeral())),
            status_cache: Mutex::new(Default::default()),
            refusals: Mutex::new(Default::default()),
            local_login: opts.local_login,
            predefined_factory_defaults: opts.predefined_factory_defaults,
            local_runner_hash: opts.local_runner_hash,
        }))
    }

    pub(crate) fn operator_token_ok(&self, token: &str) -> Option<Caller> {
        let h = tokens::hash(token);
        let list = self.operator_tokens.read().unwrap_or_else(|e| e.into_inner());
        // Check every entry so timing does not reveal which one matched.
        let mut found: Option<&OperatorToken> = None;
        for t in list.iter() {
            if tokens::hashes_equal(&t.hash, &h) {
                found = Some(t);
            }
        }
        found.map(|t| Caller::Operator {
            hash: Some(h),
            factories: t.factories.clone(),
        })
    }

    /// Reloads the token copy after a change to `operator_tokens`.
    pub fn reload_operator_tokens(&self, db: &Db) -> anyhow::Result<()> {
        let list = db.active_operator_tokens()?;
        *self.operator_tokens.write().unwrap_or_else(|e| e.into_inner()) = list;
        Ok(())
    }

    /// The bearer token the scheduler calls `createRun` with.
    pub fn service_token(&self) -> &str {
        &self.service_token
    }

    /// Whether `hash` is the token of the runners `forge serve` started beside itself.
    pub fn is_local_runner(&self, hash: &str) -> bool {
        self.local_runner_hash
            .as_deref()
            .is_some_and(|h| tokens::hashes_equal(h, hash))
    }

    /// The endpoints the local runners serve, as `(factory, name, provider)`: `host` in every
    /// factory, and each Linux runner file's name as a `docker` endpoint. An endpoint an operator
    /// gave another provider is left to that provider's runners.
    pub fn local_endpoints(&self) -> Vec<(String, String, String)> {
        let db = self.db();
        let Ok(factories) = db.factories() else {
            return Vec::new();
        };
        let rows = db.runner_endpoint_providers().unwrap_or_default();
        let mut out = Vec::new();
        for f in factories {
            let provider_of = |name: &str| {
                rows.iter()
                    .find(|(rf, rn, _)| *rf == f.id && rn == name)
                    .map(|(_, _, p)| p.as_str())
            };
            if provider_of(runs::HOST_RUNNER) == Some("host") {
                out.push((f.id.clone(), runs::HOST_RUNNER.to_string(), "host".to_string()));
            }
            for name in local_docker_runners(Path::new(&f.source)) {
                if provider_of(&name) == Some("docker") {
                    out.push((f.id.clone(), name, "docker".to_string()));
                }
            }
        }
        out
    }

    /// Adds, with no token of their own, the endpoints [`AppState::local_endpoints`] serves and
    /// that do not exist yet.
    pub fn ensure_local_endpoints(&self) -> anyhow::Result<()> {
        let db = self.db();
        ensure_local_endpoints(&db)
    }

    fn service_token_ok(&self, token: &str) -> bool {
        tokens::hashes_equal(&self.service_hash, &tokens::hash(token))
    }

    /// Whether this `forge serve` runs its own runners on the user's own logins: see
    /// [`runs::Env::local_login`].
    pub fn local_login(&self) -> bool {
        self.local_login
    }

    /// Shared by GitHub discovery and built-in runner checkout.
    pub(crate) fn local_github_token(&self) -> Option<String> {
        if !self.local_login() {
            return None;
        }
        self.secret("GITHUB_TOKEN").or_else(|| self.secret("GH_TOKEN"))
    }

    /// Reads a secret from `forge serve`'s environment.
    pub fn secret(&self, name: &str) -> Option<String> {
        (self.secrets)(name)
    }

    /// Keeps a refused delivery for the fleet's "needs a person" list.
    pub fn record_refusal(&self, r: crate::fleet::Refusal) {
        let mut q = self.refusals.lock().unwrap_or_else(|e| e.into_inner());
        q.push_back(r);
        while q.len() > crate::fleet::REFUSALS_KEPT {
            q.pop_front();
        }
    }

    pub fn refusals(&self) -> Vec<crate::fleet::Refusal> {
        self.refusals
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .cloned()
            .collect()
    }

    /// A factory's cached status, when it is younger than `max_age_ms`.
    pub fn cached_status(&self, factory: &str, max_age_ms: i64) -> Option<(Value, Vec<Value>)> {
        let c = self.status_cache.lock().unwrap_or_else(|e| e.into_inner());
        let (at, v, n) = c.get(factory)?;
        (self.now() - at <= max_age_ms).then(|| (v.clone(), n.clone()))
    }

    pub fn cache_status(&self, factory: &str, v: &Value, needs: &[Value]) {
        let now = self.now();
        self.status_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(factory.to_string(), (now, v.clone(), needs.to_vec()));
    }

    /// Drops a factory's cached status, after a write that changes it.
    pub fn forget_status(&self, factory: &str) {
        self.status_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(factory);
    }

    /// One spec-file write at a time.
    pub fn factory_write_lock(&self) -> MutexGuard<'_, ()> {
        self.factory_write.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn console(&self) -> &Console {
        &self.console
    }

    pub fn db(&self) -> MutexGuard<'_, Db> {
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Unix milliseconds, with the test offset.
    pub fn now(&self) -> i64 {
        crate::db::now_ms() + self.clock_offset_ms.load(Ordering::Relaxed)
    }

    /// Moves this server's clock forward, for tests.
    pub fn advance_clock(&self, ms: i64) {
        self.clock_offset_ms.fetch_add(ms, Ordering::Relaxed);
    }

    pub fn lease_ms(&self) -> i64 {
        self.lease_ms
    }

    pub fn env(&self) -> runs::Env<'_> {
        runs::Env {
            now: self.now(),
            lease_ms: self.lease_ms,
            secret: self.secrets.as_ref(),
            local_login: self.local_login,
        }
    }

    /// Expires leases and wall-clock budgets now.
    pub fn tick(&self) -> anyhow::Result<()> {
        let env = self.env();
        let mut db = self.db();
        let tx = db.conn().transaction()?;
        runs::tick(&tx, &env).map_err(|e| anyhow::anyhow!("{e}"))?;
        tx.commit()?;
        Ok(())
    }
}

// ---- problems ------------------------------------------------------------------------------

pub fn problem(status: StatusCode, detail: impl Into<String>, extra: Value) -> Response {
    let mut body = json!({
        "type": "about:blank",
        "title": status.canonical_reason().unwrap_or(""),
        "status": status.as_u16(),
        "detail": detail.into(),
    });
    if let (Some(b), Value::Object(extra)) = (body.as_object_mut(), extra) {
        b.extend(extra);
    }
    let mut resp = (status, body.to_string()).into_response();
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/problem+json"),
    );
    resp
}

fn unauthorized(op: &Operation, detail: &str) -> Response {
    let mut r = problem(StatusCode::UNAUTHORIZED, detail, json!({ "operationId": op.id }));
    r.headers_mut()
        .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
    r
}

// ---- handlers ------------------------------------------------------------------------------

type HandlerFuture = Pin<Box<dyn Future<Output = Response> + Send>>;
pub type Handler = fn(Arc<AppState>, Request) -> HandlerFuture;

/// Handlers by `operationId`. An operation in the document without an entry here returns 501.
pub fn handlers() -> BTreeMap<&'static str, Handler> {
    let mut m: BTreeMap<&'static str, Handler> = BTreeMap::new();
    m.insert("validateFactory", |s, r| Box::pin(validate_factory(s, r)));
    m.insert("getFactory", |s, r| Box::pin(get_factory(s, r)));
    m.insert("listRuns", |s, r| Box::pin(api_runs::list_runs(s, r)));
    m.insert("createRun", |s, r| Box::pin(api_runs::create_run(s, r)));
    m.insert("rerun", |s, r| Box::pin(api_runs::rerun(s, r)));
    m.insert("getRun", |s, r| Box::pin(api_runs::get_run(s, r)));
    m.insert("cancelRun", |s, r| Box::pin(api_runs::cancel_run(s, r)));
    m.insert("answerGate", |s, r| Box::pin(api_runs::answer_gate(s, r)));
    m.insert("scoreRun", |s, r| Box::pin(api_runs::score_run(s, r)));
    m.insert("createBenchmarkTrial", |s, r| {
        Box::pin(api_bench::create_benchmark_trial(s, r))
    });
    m.insert("listBenchmarkTrials", |s, r| {
        Box::pin(api_bench::list_benchmark_trials(s, r))
    });
    m.insert("registerRunner", |s, r| Box::pin(api_runs::register_runner(s, r)));
    m.insert("listRunners", |s, r| Box::pin(api_runs::list_runners(s, r)));
    m.insert("claimSession", |s, r| Box::pin(api_runs::claim_session(s, r)));
    m.insert("heartbeatSession", |s, r| Box::pin(api_runs::heartbeat_session(s, r)));
    m.insert("renewCloudIdentity", |s, r| {
        Box::pin(api_runs::renew_cloud_identity(s, r))
    });
    m.insert("appendSessionLog", |s, r| Box::pin(api_runs::append_session_log(s, r)));
    m.insert("getSessionLog", |s, r| Box::pin(api_runs::get_session_log(s, r)));
    m.insert("submitSessionResult", |s, r| {
        Box::pin(api_runs::submit_session_result(s, r))
    });
    m.insert("putRunnerEndpoint", |s, r| {
        Box::pin(api_runs::put_runner_endpoint(s, r))
    });
    m.insert("putFactoryResource", |s, r| {
        Box::pin(api_factory::put_factory_resource(s, r))
    });
    m.insert("putExecutor", |s, r| Box::pin(api_factory::put_executor(s, r)));
    m.insert("listFactories", |s, r| Box::pin(api_factories::list_factories(s, r)));
    m.insert("putFactory", |s, r| Box::pin(api_factories::put_factory(s, r)));
    m.insert("deleteFactory", |s, r| Box::pin(api_factories::delete_factory(s, r)));
    m.insert("createRunnerToken", |s, r| {
        Box::pin(api_factories::create_runner_token(s, r))
    });
    m.insert("listRunnerTokens", |s, r| {
        Box::pin(api_factories::list_runner_tokens(s, r))
    });
    m.insert("revokeRunnerToken", |s, r| {
        Box::pin(api_factories::revoke_runner_token(s, r))
    });
    m.insert("listOperatorTokens", |s, r| {
        Box::pin(api_factories::list_operator_tokens(s, r))
    });
    m.insert("createOperatorToken", |s, r| {
        Box::pin(api_factories::create_operator_token(s, r))
    });
    m.insert("revokeOperatorToken", |s, r| {
        Box::pin(api_factories::revoke_operator_token(s, r))
    });
    m.insert("ingestWebhook", |s, r| Box::pin(api_intake::ingest_webhook(s, r)));
    m.insert("ingestProviderEvent", |s, r| {
        Box::pin(api_intake::ingest_provider_event(s, r))
    });
    m.insert("listDeliveries", |s, r| Box::pin(api_intake::list_deliveries(s, r)));
    m.insert("resetGithubIssueCache", |s, r| {
        Box::pin(crate::github_poll::reset_issue_cache(s, r))
    });
    m.insert("getDelivery", |s, r| Box::pin(api_intake::get_delivery(s, r)));
    m.insert("getOidcConfiguration", |s, r| Box::pin(oidc_configuration(s, r)));
    m.insert("getOidcKeys", |s, r| Box::pin(oidc_keys(s, r)));
    // Phase 11: the fleet console.
    m.insert("getFleet", |s, r| Box::pin(api_fleet::get_fleet(s, r)));
    m.insert("getFactoryStatus", |s, r| Box::pin(api_fleet::get_factory_status(s, r)));
    m.insert("listFleetRuns", |s, r| Box::pin(api_fleet::list_fleet_runs(s, r)));
    m.insert("listFleetDeliveries", |s, r| {
        Box::pin(api_fleet::list_fleet_deliveries(s, r))
    });
    m.insert("listFleetSessions", |s, r| {
        Box::pin(api_fleet::list_fleet_sessions(s, r))
    });
    m.insert("listSessions", |s, r| Box::pin(api_fleet::list_sessions(s, r)));
    m.insert("deleteFactoryResource", |s, r| {
        Box::pin(api_fleet::delete_factory_resource(s, r))
    });
    m.insert("listExecutors", |s, r| Box::pin(api_fleet::list_executors(s, r)));
    m.insert("deleteExecutor", |s, r| Box::pin(api_fleet::delete_executor(s, r)));
    m.insert("putDefaultExecutor", |s, r| {
        Box::pin(api_fleet::put_default_executor(s, r))
    });
    m.insert("listFactorySecrets", |s, r| {
        Box::pin(api_fleet::list_factory_secrets(s, r))
    });
    m.insert("getFactoryIntake", |s, r| Box::pin(api_fleet::get_factory_intake(s, r)));
    m.insert("getRunnerEndpoint", |s, r| {
        Box::pin(api_fleet::get_runner_endpoint(s, r))
    });
    m.insert("deleteRunnerEndpoint", |s, r| {
        Box::pin(api_fleet::delete_runner_endpoint(s, r))
    });
    m.insert("listScores", |s, r| Box::pin(api_fleet::list_scores(s, r)));
    m.insert("rescoreRun", |s, r| Box::pin(api_runs::rescore_run(s, r)));
    m.insert("listForgeLinks", |s, r| Box::pin(api_fleet::list_forge_links(s, r)));
    m.insert("putForgeLink", |s, r| Box::pin(api_fleet::put_forge_link(s, r)));
    m.insert("deleteForgeLink", |s, r| Box::pin(api_fleet::delete_forge_link(s, r)));
    m.insert("listAuditEvents", |s, r| {
        Box::pin(crate::audit::list_audit_events(s, r))
    });
    // Phase 10: contributions.
    m.insert("listCodeHosts", |s, r| {
        Box::pin(crate::api_contrib::list_code_hosts(s, r))
    });
    m.insert("putCodeHost", |s, r| Box::pin(crate::api_contrib::put_code_host(s, r)));
    m.insert("deleteCodeHost", |s, r| {
        Box::pin(crate::api_contrib::delete_code_host(s, r))
    });
    m.insert("listContributions", |s, r| {
        Box::pin(crate::api_contrib::list_contributions(s, r))
    });
    m.insert("getAgentReadiness", |s, r| Box::pin(crate::api_readiness::report(s, r)));
    m.insert("searchRepositories", |s, r| {
        Box::pin(crate::api_contrib::search_repositories(s, r))
    });
    m.insert("getContribution", |s, r| {
        Box::pin(crate::api_contrib::get_contribution(s, r))
    });
    m.insert("getFactoryChanges", |s, r| {
        Box::pin(crate::changes::get_factory_changes(s, r))
    });
    m.insert("publishFactoryChanges", |s, r| {
        Box::pin(crate::changes::publish_factory_changes(s, r))
    });
    m.insert("discardFactoryChange", |s, r| {
        Box::pin(crate::changes::discard_factory_change(s, r))
    });
    m.insert("syncFactory", |s, r| Box::pin(crate::changes::sync_factory(s, r)));
    m
}

/// The factory of a public route, when it exists and is not removed.
fn public_factory(state: &AppState, req: &Request) -> Option<String> {
    let id = api_runs::segment(req, 2);
    if !factories::id_ok(&id) {
        return None;
    }
    state
        .db()
        .factory(&id)
        .ok()
        .flatten()
        .filter(|f| f.removed_at.is_none())
        .map(|f| f.id)
}

fn cacheable(body: Value) -> Response {
    let mut r = axum::Json(body).into_response();
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=300"));
    r
}

/// `GET /factories/{factory}/oidc/.well-known/openid-configuration`: the factory's issuer.
async fn oidc_configuration(state: Arc<AppState>, req: Request) -> Response {
    match public_factory(&state, &req) {
        Some(f) => cacheable(crate::oidc::configuration(&state.config.api, &f)),
        None => problem(StatusCode::NOT_FOUND, "no such issuer", json!({})),
    }
}

/// `GET /factories/{factory}/oidc/jwks`: the key that signs session tokens.
async fn oidc_keys(state: Arc<AppState>, req: Request) -> Response {
    match public_factory(&state, &req) {
        Some(_) => cacheable(state.oidc.jwks()),
        None => problem(StatusCode::NOT_FOUND, "no such issuer", json!({})),
    }
}

/// The factory `dispatch` resolved for this request.
pub fn factory_ctx(req: &Request) -> FactoryCtx {
    req.extensions()
        .get::<FactoryCtx>()
        .cloned()
        .expect("dispatch resolves the factory")
}

pub(crate) async fn checked(root: PathBuf) -> Result<validate::Checked, Response> {
    tokio::task::spawn_blocking(move || validate::check(&root))
        .await
        .map_err(|e| {
            tracing::error!("validation task failed: {e}");
            problem(
                StatusCode::INTERNAL_SERVER_ERROR,
                "validation failed unexpectedly",
                json!({}),
            )
        })
}

async fn validate_factory(_state: Arc<AppState>, req: Request) -> Response {
    match checked(factory_ctx(&req).root).await {
        Ok(c) => axum::Json(c.report).into_response(),
        Err(r) => r,
    }
}

async fn get_factory(_state: Arc<AppState>, req: Request) -> Response {
    let root = factory_ctx(&req).root;
    let c = match checked(root.clone()).await {
        Ok(c) => c,
        Err(r) => return r,
    };
    let (mut body, etag) = inspect::view(&c);
    if api_runs::query(&req, "resolved").is_some_and(|v| v == "true" || v == "1") {
        api_fleet::add_resolved(&mut body, &c);
    }
    let with_source = api_runs::query(&req, "source").is_some_and(|v| v == "true" || v == "1");
    let filled = tokio::task::spawn_blocking(move || {
        if with_source {
            api_factory::add_sources(&mut body, &root);
        }
        if let (Some(status), Some(b)) = (git::status(&root), body.as_object_mut()) {
            b.insert("git".into(), status);
        }
        body
    })
    .await;
    let body = match filled {
        Ok(b) => b,
        Err(e) => {
            tracing::error!("getFactory task: {e}");
            return problem(
                StatusCode::INTERNAL_SERVER_ERROR,
                "reading the factory failed",
                json!({}),
            );
        }
    };
    let matches = req
        .headers()
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(|t| t.trim() == etag || t.trim() == "*"));
    let mut resp = if matches {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        axum::Json(body).into_response()
    };
    resp.headers_mut()
        .insert(header::ETAG, HeaderValue::from_str(&etag).expect("etag is ASCII"));
    resp
}

/// Authenticates, then runs the handler for `op` or answers 501.
pub(crate) async fn dispatch(state: Arc<AppState>, op: &'static Operation, mut req: Request) -> Response {
    let handler = handlers().get(op.id.as_str()).copied();
    if op.needs_credential() {
        // An operation that has not landed answers 501 to an operator, whatever credential it
        // will take when it lands.
        let accepts_operator = op.accepts("operatorToken") || op.accepts("adminToken");
        let operator_route = accepts_operator || handler.is_none();
        let caller = if accepts_operator && req.extensions().get::<LocalAdmin>().is_some() {
            Some(Caller::Operator {
                hash: None,
                factories: None,
            })
        } else {
            let Some(token) = bearer(req.headers()) else {
                return unauthorized(op, "this operation requires a bearer token");
            };
            authenticate_bearer(&state, op, token, operator_route, handler.is_some())
        };
        let caller = match caller {
            Some(c) => c,
            None => {
                let wanted = match (operator_route, op.accepts("runnerToken") && handler.is_some()) {
                    (true, false) => "an admin or operator token (forge_op_...)",
                    (false, true) => "a runner token (forge_rn_...) bound to the session's runner endpoint",
                    _ => "an admin or operator token (forge_op_...) or a runner token (forge_rn_...)",
                };
                return unauthorized(
                    op,
                    &format!("the bearer token is not valid for this operation; it takes {wanted}"),
                );
            }
        };
        if handler.is_some() && op.accepts("adminToken") && !op.accepts("operatorToken") && !caller.is_admin() {
            return problem(
                StatusCode::FORBIDDEN,
                format!("{} takes the admin token", op.id),
                json!({ "operationId": op.id }),
            );
        }
        // Operations under a factory: the factory must exist and the token must reach it. A
        // factory the token does not reach looks the same as one that does not exist.
        if handler.is_some() && op.path.starts_with("/factories/{factory}/") {
            let id = api_runs::segment(&req, 2);
            let row = if caller.sees(&id) && factories::id_ok(&id) {
                state
                    .db()
                    .factory(&id)
                    .ok()
                    .flatten()
                    .filter(|f| f.removed_at.is_none())
            } else {
                None
            };
            let Some(row) = row else {
                return problem(
                    StatusCode::NOT_FOUND,
                    format!("no factory `{id}`"),
                    json!({ "operationId": op.id }),
                );
            };
            req.extensions_mut().insert(FactoryCtx {
                id: row.id,
                root: PathBuf::from(row.source),
                enabled: row.enabled,
            });
        }
        req.extensions_mut().insert(caller);
    }
    if state.predefined_factory_defaults && retired_factory_operation(&op.id) {
        return problem(
            StatusCode::GONE,
            "this setting has been retired. Forge reads the factory directory and manages its runners automatically",
            json!({ "operationId": op.id }),
        );
    }
    let audit = handler.is_some().then(|| crate::audit::Pending::of(op, &req)).flatten();
    match handler {
        Some(h) => {
            let written = (!matches!(*req.method(), Method::GET | Method::HEAD)
                && op.path.starts_with("/factories/{factory}"))
            .then(|| api_runs::segment(&req, 2));
            let resp = h(state.clone(), req).await;
            if let Some(f) = written {
                state.forget_status(&f);
            }
            if let Some(a) = audit {
                a.record(&state, resp.status().as_u16()).await;
            }
            resp
        }
        None => problem(
            StatusCode::NOT_IMPLEMENTED,
            format!(
                "{} lands in phase {}; this server implements phases {}",
                op.id,
                op.phase,
                api_doc::BUILT_PHASES
                    .iter()
                    .map(|p| p.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            json!({ "operationId": op.id, "phase": op.phase }),
        ),
    }
}

pub(crate) fn retired_factory_operation(operation: &str) -> bool {
    matches!(
        operation,
        "putExecutor"
            | "deleteExecutor"
            | "putDefaultExecutor"
            | "putRunnerEndpoint"
            | "deleteRunnerEndpoint"
            | "createRunnerToken"
            | "revokeRunnerToken"
            | "publishFactoryChanges"
            | "discardFactoryChange"
            | "syncFactory"
    )
}

fn authenticate_bearer(
    state: &AppState,
    op: &Operation,
    token: &str,
    operator_route: bool,
    implemented: bool,
) -> Option<Caller> {
    if let Some(caller) = operator_route.then(|| state.operator_token_ok(token)).flatten() {
        return Some(caller);
    }
    if implemented && op.accepts("serviceCredential") && state.service_token_ok(token) {
        return Some(Caller::Service);
    }
    if !implemented || !op.accepts("runnerToken") {
        return None;
    }
    let hash = tokens::hash(token);
    if state.is_local_runner(&hash) {
        // A factory or runner file added since the last registration gets its endpoint.
        if op.id == "registerRunner"
            && let Err(e) = state.ensure_local_endpoints()
        {
            tracing::error!("local runner endpoints: {e:#}");
        }
        Some(Caller::Runner {
            hash,
            endpoints: state.local_endpoints(),
        })
    } else if !state.predefined_factory_defaults {
        let endpoints = state.db().runner_endpoints_for(&hash).unwrap_or_default();
        (!endpoints.is_empty()).then_some(Caller::Runner { hash, endpoints })
    } else {
        None
    }
}

pub(crate) fn bearer(headers: &HeaderMap) -> Option<&str> {
    let v = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = v.split_once(' ')?;
    (scheme.eq_ignore_ascii_case("bearer") && !token.trim().is_empty()).then(|| token.trim())
}

// ---- Host and Origin -----------------------------------------------------------------------

/// The routes a webhook sender calls: `POST /factories/{factory}/webhooks/{name}` and
/// `POST /factories/{factory}/providers/{provider}/events`. They authenticate the sender
/// themselves, so they may also answer the `FORGE_INGRESS_HOSTS` names.
fn is_intake_route(method: &Method, path: &str) -> bool {
    if *method != Method::POST {
        return false;
    }
    let parts: Vec<&str> = path.strip_prefix('/').unwrap_or(path).split('/').collect();
    if parts.iter().any(|p| p.is_empty()) {
        return false;
    }
    matches!(
        parts.as_slice(),
        ["factories", _, "webhooks", _] | ["factories", _, "providers", _, "events"]
    )
}

/// Refuses a foreign `Host` (421) on every route, which blocks DNS rebinding against a loopback
/// bind, and a foreign `Origin` (403) on state-changing requests. A `FORGE_INGRESS_HOSTS` name is
/// answered on the intake routes and refused everywhere else.
async fn guard(State(state): State<Arc<AppState>>, mut req: Request, next: Next) -> Response {
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .map(str::to_string)
        .or_else(|| req.uri().authority().map(|a| a.to_string()));
    let origin = state.config.origin();
    let host = host
        .as_deref()
        .and_then(|h| split_host_port(h, origin.default_port()).ok());
    let api_host = host.as_ref().is_some_and(|hp| state.hosts.contains(hp));
    let intake_host = host.as_ref().is_some_and(|hp| state.config.ingress_hosts.contains(hp))
        && is_intake_route(req.method(), req.uri().path());
    if !api_host && !intake_host {
        return problem(
            StatusCode::MISDIRECTED_REQUEST,
            "the Host header does not name this server",
            json!({}),
        );
    }
    // A console on another forge listed in FORGE_CONSOLE_ORIGINS (phase 11).
    let console_origin: Option<String> = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|o| o.to_str().ok())
        .filter(|o| state.config.console_origins.iter().any(|a| a.eq_ignore_ascii_case(o)))
        .map(str::to_string);
    // A preflight from a listed console is answered; any other finds no route (405), so a
    // browser never sends the request it asked about.
    if *req.method() == Method::OPTIONS
        && req.headers().contains_key(header::ACCESS_CONTROL_REQUEST_METHOD)
        && let Some(o) = console_origin.as_deref()
    {
        return preflight(o);
    }
    let safe = matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    // A browser marks a request another site started; refuse it even when it sends no Origin.
    let fetched_cross_site = req
        .headers()
        .get("sec-fetch-site")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("cross-site") || v.eq_ignore_ascii_case("same-site"));
    if !safe && fetched_cross_site && console_origin.is_none() {
        return problem(
            StatusCode::FORBIDDEN,
            "the request was started by another site",
            json!({}),
        );
    }
    if (!safe || req.uri().path() == "/mcp")
        && let Some(origin) = req.headers().get(header::ORIGIN)
    {
        let ok = origin
            .to_str()
            .ok()
            .is_some_and(|o| state.origins.iter().any(|a| a.eq_ignore_ascii_case(o)) || console_origin.is_some());
        if !ok {
            return problem(
                StatusCode::FORBIDDEN,
                "the request came from a foreign Origin",
                json!({}),
            );
        }
    }
    if state.no_auth
        && state.config.listen.ip().is_loopback()
        && api_host
        && let Some((host, port)) = host
        && local_admin_request(
            req.headers(),
            Origin {
                scheme: origin.scheme,
                host,
                port,
            },
        )
    {
        req.extensions_mut().insert(LocalAdmin);
    }
    let mut resp = next.run(req).await;
    let h = resp.headers_mut();
    if let Some(o) = console_origin.as_deref().and_then(|o| HeaderValue::from_str(o).ok()) {
        h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, o);
        h.insert(header::ACCESS_CONTROL_EXPOSE_HEADERS, HeaderValue::from_static("ETag"));
    }
    if !state.config.console_origins.is_empty() {
        h.append(header::VARY, HeaderValue::from_static("Origin"));
    }
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-store"));
    resp
}

/// Granted by the HTTP guard, so internal dispatch and MCP keep their own credentials.
#[derive(Clone)]
struct LocalAdmin;

fn local_admin_request(headers: &HeaderMap, origin: Origin) -> bool {
    // Explicit credentials still follow their normal role restrictions. Browser requests from
    // another origin require a token, even for reads and configured linked consoles.
    !headers.contains_key(header::AUTHORIZATION)
        && headers.get(header::ORIGIN).is_none_or(|value| {
            value
                .to_str()
                .is_ok_and(|value| value.eq_ignore_ascii_case(&origin.serialize()))
        })
        && headers.get("sec-fetch-site").is_none_or(|value| {
            value
                .to_str()
                .is_ok_and(|value| matches!(value, "same-origin" | "none"))
        })
}

/// Answers a CORS preflight from an origin in `FORGE_CONSOLE_ORIGINS`. Credentials are never
/// allowed, since tokens travel in the `Authorization` header and no cookie is used.
fn preflight(origin: &str) -> Response {
    let mut r = StatusCode::NO_CONTENT.into_response();
    let h = r.headers_mut();
    h.insert(header::VARY, HeaderValue::from_static("Origin"));
    if let Ok(o) = HeaderValue::from_str(origin) {
        h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, o);
        h.insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("GET, PUT, POST, DELETE"),
        );
        h.insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static(
                "authorization, content-type, if-match, if-none-match, mcp-protocol-version, mcp-method, mcp-name",
            ),
        );
        h.insert(header::ACCESS_CONTROL_MAX_AGE, HeaderValue::from_static("600"));
    }
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

// ---- documentation -------------------------------------------------------------------------

const DOCS_HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>Forge Factory API</title>
<link rel="icon" type="image/png" href="/docs/favicon-32x32.png">
<link rel="stylesheet" href="/docs/swagger-ui.css">
</head>
<body>
<div id="swagger-ui"></div>
<script src="/docs/swagger-ui-bundle.js"></script>
<script src="/docs/init.js"></script>
</body>
</html>
"#;

const DOCS_INIT: &str = r#"window.ui = SwaggerUIBundle({
  url: "/openapi.json",
  dom_id: "\#swagger-ui",
  deepLinking: true,
  displayOperationId: true,
  persistAuthorization: false,
  tryItOutEnabled: false
});
"#;

const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; font-src 'self' data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

fn asset(body: &'static [u8], content_type: &'static str) -> Response {
    let mut r = Body::from(body).into_response();
    let h = r.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=3600"));
    r
}

async fn docs_page() -> Response {
    let mut r = asset(DOCS_HTML.as_bytes(), "text/html; charset=utf-8");
    r.headers_mut()
        .insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(CSP));
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

async fn docs_asset(axum::extract::Path(file): axum::extract::Path<String>) -> Response {
    match file.as_str() {
        "swagger-ui-bundle.js" => asset(
            include_bytes!("../assets/swagger-ui/swagger-ui-bundle.js"),
            "text/javascript; charset=utf-8",
        ),
        "swagger-ui.css" => asset(
            include_bytes!("../assets/swagger-ui/swagger-ui.css"),
            "text/css; charset=utf-8",
        ),
        "favicon-32x32.png" => asset(include_bytes!("../assets/swagger-ui/favicon-32x32.png"), "image/png"),
        "init.js" => asset(DOCS_INIT.as_bytes(), "text/javascript; charset=utf-8"),
        "LICENSE" => asset(
            include_bytes!("../assets/swagger-ui/LICENSE"),
            "text/plain; charset=utf-8",
        ),
        _ => problem(StatusCode::NOT_FOUND, "no such file", json!({})),
    }
}

async fn openapi_json(State(state): State<Arc<AppState>>) -> Response {
    let mut r = state.openapi_json.clone().into_response();
    r.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
    r
}

// ---- console -------------------------------------------------------------------------------

async fn console_redirect() -> Response {
    let mut r = StatusCode::FOUND.into_response();
    r.headers_mut()
        .insert(header::LOCATION, HeaderValue::from_static("/console/"));
    r
}

const NO_CONSOLE: &str = "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><title>Forge console</title></head>\n<body><h1>The console is not built into this server</h1>\n<p>Run <code>make console</code> and start <code>forge serve</code> with <code>FORGE_CONSOLE_DIR=apps/console/out</code>, or build Forge with <code>make build</code>, which embeds it. The API and its documentation at <a href=\"/docs\">/docs</a> work without it.</p></body></html>\n";

fn console_asset(a: &console::Asset) -> Response {
    let mut r = Body::from(a.body.clone().into_owned()).into_response();
    let h = r.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(a.content_type));
    if a.immutable {
        h.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("public, max-age=31536000, immutable"),
        );
    }
    if let Some(csp) = &a.csp
        && let Ok(v) = HeaderValue::from_str(csp)
    {
        h.insert(header::CONTENT_SECURITY_POLICY, v);
        h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
        h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    }
    r
}

async fn console_file(State(state): State<Arc<AppState>>, req: Request) -> Response {
    let c = state.console();
    if c.is_empty() {
        let mut r = (StatusCode::SERVICE_UNAVAILABLE, NO_CONSOLE).into_response();
        let h = r.headers_mut();
        h.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/html; charset=utf-8"),
        );
        h.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("default-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"),
        );
        return r;
    }
    let path = req.uri().path().strip_prefix(console::BASE).unwrap_or("");
    match c.lookup(path) {
        Some(a) if a.csp.is_some() => {
            // The page may call each linked forge (phase 11).
            let st = state.clone();
            let origins = tokio::task::spawn_blocking(move || api_fleet::link_origins(&st))
                .await
                .unwrap_or_default();
            let mut a = a.clone();
            a.csp = a.csp.map(|p| api_fleet::console_csp(&p, &origins));
            console_asset(&a)
        }
        Some(a) => console_asset(a),
        None => match c.not_found() {
            Some(a) => {
                let mut r = console_asset(a);
                *r.status_mut() = StatusCode::NOT_FOUND;
                r
            }
            None => problem(StatusCode::NOT_FOUND, "no such file", json!({})),
        },
    }
}

// ---- router and serve ----------------------------------------------------------------------

/// A router that serves `op` alone, through the same authentication and dispatch as [`app`].
/// For tests of an operation the document does not define yet, such as one that has not landed.
#[doc(hidden)]
pub fn route_one(state: Arc<AppState>, op: &'static Operation) -> Router {
    let method = Method::from_bytes(op.method.as_bytes()).expect("HTTP method");
    let filter = MethodFilter::try_from(method).expect("supported HTTP method");
    let mr = MethodRouter::new().on(filter, move |State(s): State<Arc<AppState>>, req: Request| {
        dispatch(s, op, req)
    });
    Router::new().route(&op.path, mr).with_state(state)
}

pub fn app(state: Arc<AppState>) -> Router {
    let mut by_path: BTreeMap<&str, Vec<&'static Operation>> = BTreeMap::new();
    for op in api_doc::operations() {
        by_path.entry(op.path.as_str()).or_default().push(op);
    }
    let mut router: Router<Arc<AppState>> = Router::new();
    for (path, ops) in by_path {
        let mut mr: MethodRouter<Arc<AppState>> = MethodRouter::new();
        for op in ops {
            let method = Method::from_bytes(op.method.as_bytes()).expect("HTTP method");
            let filter = MethodFilter::try_from(method).expect("supported HTTP method");
            mr = mr.on(filter, move |State(s): State<Arc<AppState>>, req: Request| {
                dispatch(s, op, req)
            });
        }
        router = router.route(path, mr);
    }
    router
        .route("/mcp", post(crate::mcp::post))
        .route("/openapi.json", get(openapi_json))
        .route("/docs", get(docs_page))
        .route("/docs/", get(docs_page))
        .route("/docs/{file}", get(docs_asset))
        .route("/", get(console_redirect))
        .route(console::BASE, get(console_redirect))
        .route("/console/", get(console_file))
        .route("/console/{*path}", get(console_file))
        .fallback(|| async { problem(StatusCode::NOT_FOUND, "no such route", json!({})) })
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        .with_state(state)
}

/// Where `forge serve` keeps the OIDC signing key when `FORGE_OIDC_KEY` is unset: beside the
/// database, as `<database file>.oidc-key`.
pub fn oidc_key_path(db: &std::path::Path) -> PathBuf {
    let mut name = db
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_else(|| "forge.sqlite".into());
    name.push(".oidc-key");
    db.with_file_name(name)
}

#[derive(Default)]
pub struct ServeOptions {
    pub no_auth: bool,
    pub rotate_admin_token: bool,
    pub rotate_host_runner_token: bool,
    /// Start runners beside the server: called once the server listens, with what they need.
    /// `None` starts none. With runners, the server also takes credentials from this machine's
    /// logins: `GITHUB_TOKEN` from `gh auth token`, and Claude Code's own sign-in for a host
    /// session whose auth secret is unset.
    pub local_runners: Option<Box<dyn FnOnce(LocalRunners) + Send>>,
}

/// What [`ServeOptions::local_runners`] gets: enough to start `forge agent` in this process.
#[derive(Debug, Clone)]
pub struct LocalRunners {
    /// The URL to call, `FORGE_API`.
    pub api: String,
    /// A runner token made for this process only. The server binds it to the `host` endpoint of
    /// every factory and the `docker` endpoint of every Linux runner file.
    pub token: String,
    /// The programs the runners may start: `FORGE_RUNNER_ALLOWED_EXECUTABLES`, or else the first
    /// element of every executor's argv when the server started.
    pub allowed: Vec<String>,
    /// Whether any factory has a Linux runner file, which a docker runner would serve.
    pub docker_runner_files: bool,
    /// Where session workspaces go: `.forge-agent` beside the database.
    pub workdir: PathBuf,
}

/// The executor `forge serve` sets when none is set and `FORGE_EXECUTORS` is empty, marked so
/// that `FORGE_EXECUTORS` or an operator's edit replaces it.
pub const DEFAULT_EXECUTORS_BY: &str = "forge serve (default)";

/// Claude Code reads the prompt on stdin.
pub fn default_executors() -> Vec<(String, Vec<String>)> {
    vec![(
        "claude-code".to_string(),
        ["claude", "-p", "--model", "{model}"].map(String::from).to_vec(),
    )]
}

/// The names of `root/runners/*.yaml` files whose `platform.os` is `linux`, sorted.
pub fn local_docker_runners(root: &Path) -> Vec<String> {
    let Ok(dir) = std::fs::read_dir(root.join("runners")) else {
        return Vec::new();
    };
    let mut names: Vec<String> = dir
        .filter_map(Result::ok)
        .filter_map(|e| {
            let path = e.path();
            let name = path.file_name()?.to_str()?.strip_suffix(".yaml")?.to_string();
            if name == runs::HOST_RUNNER || !factories::id_ok(&name) {
                return None;
            }
            let doc = crate::yaml::parse_document(&std::fs::read_to_string(&path).ok()?).ok()?;
            (doc.value.pointer("/platform/os").and_then(Value::as_str) == Some("linux")).then_some(name)
        })
        .collect();
    names.sort();
    names
}

/// See [`AppState::ensure_local_endpoints`].
fn ensure_local_endpoints(db: &Db) -> anyhow::Result<()> {
    for f in db.factories()? {
        db.ensure_runner_endpoint(&f.id, runs::HOST_RUNNER, "host")?;
        for name in local_docker_runners(Path::new(&f.source)) {
            db.ensure_runner_endpoint(&f.id, &name, "docker")?;
        }
    }
    Ok(())
}

const EXECUTORS_ENV: &str = crate::db::EXECUTORS_ENV;

/// Writes forge-wide `FORGE_EXECUTORS` rows for harness types that have none or that it set
/// itself. Returns the rows it kept, with who set them.
pub fn seed_executors(db: &Db, executors: &[(String, Vec<String>)]) -> anyhow::Result<Vec<(String, String)>> {
    let mut kept = Vec::new();
    for (harness, argv) in executors {
        match db.executor_updated_by(harness)? {
            Some(by) if by != EXECUTORS_ENV && by != DEFAULT_EXECUTORS_BY => kept.push((harness.clone(), by)),
            _ => db.put_executor_at(None, harness, argv, EXECUTORS_ENV, crate::db::now_ms())?,
        }
    }
    Ok(kept)
}

/// Parses `FORGE_EXECUTORS`: a JSON object from harness type (or `default`) to an argv list.
pub fn parse_executors(text: &str) -> anyhow::Result<Vec<(String, Vec<String>)>> {
    let map: BTreeMap<String, Vec<String>> =
        serde_json::from_str(text).context("FORGE_EXECUTORS must be a JSON object of harness type to argv list")?;
    for (k, argv) in &map {
        if argv.is_empty() || argv[0].trim().is_empty() {
            bail!("FORGE_EXECUTORS.{k} needs a program as its first element");
        }
    }
    Ok(map.into_iter().collect())
}

/// Registers `FORGE_FACTORY` as the factory `default`, or moves `default` to it. Refuses a
/// directory that overlaps another factory's.
pub fn bootstrap_default(db: &Db, dir: &std::path::Path) -> anyhow::Result<()> {
    let source = factories::absolute(dir);
    for f in db.factories()? {
        if f.id != crate::db::DEFAULT_FACTORY && factories::overlaps(&source, std::path::Path::new(&f.source)) {
            bail!(
                "FORGE_FACTORY {} overlaps factory `{}` at {}; two factories may not share a directory",
                source.display(),
                f.id,
                f.source
            );
        }
    }
    if db
        .factory(crate::db::DEFAULT_FACTORY)?
        .is_some_and(|f| f.removed_at.is_some())
    {
        bail!("the factory `default` was removed; unset FORGE_FACTORY, or add the tree with forge factory add");
    }
    let name = factories::display_name(&source).unwrap_or_else(|| crate::db::DEFAULT_FACTORY.into());
    db.upsert_factory(crate::db::DEFAULT_FACTORY, &name, &source.to_string_lossy())?;
    Ok(())
}

/// Create a managed default using the same predefined files as console Setup.
fn local_starter_directory(db: &Path) -> anyhow::Result<PathBuf> {
    let root = factories::managed_root(db);
    let dir = root.join(crate::db::DEFAULT_FACTORY);
    if dir.exists() {
        if [&root, &dir]
            .into_iter()
            .all(|path| std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir()))
            && std::fs::symlink_metadata(dir.join("factory.yaml")).is_ok_and(|meta| meta.is_file())
        {
            return Ok(dir);
        }
        bail!(
            "{} already exists without a regular factory.yaml. Import a factory with FORGE_FACTORY",
            dir.display()
        );
    }
    factories::create_factory_directory(&root, &dir)?;
    let pre = crate::factory_write::Preconditions {
        if_match: None,
        if_none_match: Some("*".into()),
    };
    for (resource, source) in [
        (
            "workers/planner",
            include_str!("../../../templates/local/workers/planner/worker.md"),
        ),
        (
            "prompts/stages/plan.md",
            include_str!("../../../templates/local/stages/plan.md"),
        ),
        ("factory", include_str!("../../../templates/local/factory.yaml")),
    ] {
        crate::factory_write::put(&dir, resource, source, &pre)
            .map_err(|_| anyhow::anyhow!("could not save starter resource {resource} in {}", dir.display()))?;
    }
    Ok(dir)
}

/// Set the new defaults once. Keep the previous configuration for inspection and recovery.
pub(crate) fn retire_factory_configuration(db: &mut Db) -> anyhow::Result<()> {
    let tx = db.conn().transaction()?;
    let done: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name = 'retired_factory_settings')",
        [],
        |row| row.get(0),
    )?;
    if !done {
        tx.execute_batch(
            "CREATE TABLE retired_factory_settings AS SELECT id, enabled, git FROM factories;
             CREATE TABLE retired_executors AS SELECT * FROM executors;
             CREATE TABLE retired_runner_endpoints AS SELECT * FROM runner_endpoints;
             CREATE TABLE retired_runner_bindings AS SELECT * FROM runner_token_endpoints;
             UPDATE factories SET enabled = 1, git = NULL WHERE removed_at IS NULL;
             DELETE FROM executors WHERE factory_id IS NOT NULL OR updated_by != 'FORGE_EXECUTORS';
             DELETE FROM runner_token_endpoints;
             DELETE FROM runner_endpoints;",
        )?;
        tx.execute(
            "UPDATE runner_tokens SET revoked_at = ?1 WHERE revoked_at IS NULL",
            [crate::db::now_ms()],
        )?;
    }
    // Machines register on every startup. Preserve rows referenced by session history.
    tx.execute("UPDATE runner_machines SET names = '[]', last_seen_at = 0", [])?;
    tx.commit()?;
    Ok(())
}

/// Opens the database, issues tokens on first start, and serves until Ctrl-C.
pub async fn serve(config: Config, opts: ServeOptions) -> anyhow::Result<()> {
    if opts.no_auth && !config.listen.ip().is_loopback() {
        bail!("--no-auth requires a loopback FORGE_LISTEN address");
    }
    schemas::init();
    if opts.rotate_host_runner_token {
        bail!("external runner credentials have been retired. Forge starts its own runners");
    }
    if let Some(dir) = &config.factory
        && !dir.is_dir()
    {
        bail!("FORGE_FACTORY {} is not a directory", dir.display());
    }
    let mut db = Db::open_with(&config.db, config.factory.as_deref())?;
    let mut config = config;
    if config.factory.is_none()
        && db.factories()?.is_empty()
        && db
            .factory(crate::db::DEFAULT_FACTORY)?
            .is_none_or(|f| f.removed_at.is_none())
    {
        if Path::new("factory.yaml").is_file() {
            eprintln!("forge serve: no FORGE_FACTORY; serving the factory in this directory as `default`");
            config.factory = Some(PathBuf::from("."));
        } else {
            let dir = local_starter_directory(&config.db)?;
            eprintln!("forge serve: serving the local starter directory at {}", dir.display());
            config.factory = Some(dir);
        }
    }
    if let Some(dir) = &config.factory {
        bootstrap_default(&db, dir)?;
    }
    retire_factory_configuration(&mut db)?;
    if opts.rotate_admin_token {
        let n = db.revoke_operator_tokens()?;
        eprintln!("forge serve: revoked {n} admin token(s)");
    }
    if (!opts.no_auth || opts.rotate_admin_token) && !db.active_operator_tokens()?.iter().any(|t| t.factories.is_none())
    {
        let token = tokens::new_operator_token();
        db.add_operator_token(&tokens::hash(&token), tokens::OPERATOR_ENV)?;
        eprintln!(
            "forge serve: new admin token (shown once; export it as {}):\n{token}",
            tokens::OPERATOR_ENV
        );
    }
    if opts.no_auth {
        eprintln!("forge serve: tokenless local admin access enabled");
    }
    if let Some(text) = std::env::var("FORGE_EXECUTORS").ok().filter(|v| !v.trim().is_empty()) {
        for (harness, by) in seed_executors(&db, &parse_executors(&text)?)? {
            eprintln!("forge serve: keeping the {harness} executor set by {by}; FORGE_EXECUTORS does not replace it");
        }
    }
    if db.executors()?.is_empty() {
        let defaults = default_executors();
        for (harness, argv) in &defaults {
            db.put_executor_at(None, harness, argv, DEFAULT_EXECUTORS_BY, crate::db::now_ms())?;
        }
        eprintln!(
            "forge serve: no executors were set; using {} (set FORGE_EXECUTORS or edit them on the console's Setup page)",
            defaults
                .iter()
                .map(|(h, argv)| format!("{h} = {}", argv.join(" ")))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    let executors = db.executors()?;
    let mut options = Options {
        no_auth: opts.no_auth,
        predefined_factory_defaults: true,
        ..Options::default()
    };
    if let Some(dir) = std::env::var_os("FORGE_CONSOLE_DIR").filter(|v| !v.is_empty()) {
        let dir = PathBuf::from(dir);
        options.console = Console::from_dir(&dir).with_context(|| format!("FORGE_CONSOLE_DIR {}", dir.display()))?;
    }
    if options.console.is_empty() {
        eprintln!("forge serve: this build has no console; /console/ explains how to add one");
    }
    if let Some(v) = std::env::var("FORGE_LEASE_SECONDS")
        .ok()
        .filter(|v| !v.trim().is_empty())
    {
        options.lease_seconds = v
            .trim()
            .parse()
            .ok()
            .filter(|n: &i64| *n > 0)
            .context("FORGE_LEASE_SECONDS must be a positive whole number")?;
    }
    let key_path = std::env::var_os("FORGE_OIDC_KEY")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| oidc_key_path(&config.db));
    options.oidc = Some(Arc::new(crate::oidc::Signer::load_or_create(&key_path)?));
    let local = match opts.local_runners {
        Some(start) => {
            options.secrets = local_secrets(options.secrets.clone());
            options.local_login = true;
            if std::env::var("GITHUB_TOKEN").is_err() && (options.secrets)("GITHUB_TOKEN").is_some() {
                eprintln!("forge serve: GITHUB_TOKEN and GH_TOKEN come from `gh auth token`");
            }
            eprintln!(
                "forge serve: a claude-code session on the host runner whose auth secret is unset signs in with your own Claude Code login"
            );
            ensure_local_endpoints(&db)?;
            let token = tokens::new_runner_token();
            options.local_runner_hash = Some(tokens::hash(&token));
            let allowed = match std::env::var("FORGE_RUNNER_ALLOWED_EXECUTABLES")
                .ok()
                .filter(|v| !v.trim().is_empty())
            {
                Some(list) => list
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .collect(),
                None => db.executor_programs()?,
            };
            let docker_runner_files = db
                .factories()?
                .iter()
                .any(|f| !local_docker_runners(Path::new(&f.source)).is_empty());
            let workdir = config
                .db
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."))
                .join(".forge-agent");
            Some((
                start,
                LocalRunners {
                    api: config.api.clone(),
                    token,
                    allowed,
                    docker_runner_files,
                    workdir,
                },
            ))
        }
        None => None,
    };
    let factory_list = db.factories()?;
    let state = AppState::with_options(config.clone(), db, options)?;
    // A weak reference, so the database (and its lock) closes when the server stops.
    let ticker = Arc::downgrade(&state);
    tokio::spawn(async move {
        let mut every = tokio::time::interval(std::time::Duration::from_secs(1));
        loop {
            every.tick().await;
            let Some(s) = ticker.upgrade() else { break };
            match tokio::task::spawn_blocking(move || s.tick()).await {
                Ok(Err(e)) => tracing::error!("tick: {e}"),
                Err(e) => tracing::error!("tick task: {e}"),
                Ok(Ok(())) => {}
            }
        }
    });
    // The scheduler: schedule triggers fire through createRun with the service credential, and
    // the scorer client's sweep asks scoreRun for anything left unscored.
    let sched = Arc::downgrade(&state);
    tokio::spawn(async move {
        let mut every = tokio::time::interval(scheduler::INTERVAL);
        loop {
            every.tick().await;
            let Some(s) = sched.upgrade() else { break };
            scheduler::tick(&s).await;
            // Scoring a restart or a failed call left unfinished.
            api_runs::score_sweep(&s).await;
        }
    });
    // Poll publication requests explicitly created by an operator for factory files.
    let contrib = Arc::downgrade(&state);
    tokio::spawn(async move {
        let mut every = tokio::time::interval(std::time::Duration::from_secs(60));
        loop {
            every.tick().await;
            let Some(s) = contrib.upgrade() else { break };
            crate::changes::sweep(&s).await;
        }
    });
    if config.github_poll {
        crate::github_poll::start(&state);
    }
    let app = app(state);
    eprintln!(
        "forge serve: {} (listening on {}), factories [{}], database {}, forge-wide executors [{}]",
        config.api,
        config.listen,
        factory_list
            .iter()
            .map(|f| format!("{} {}", f.id, f.source))
            .collect::<Vec<_>>()
            .join(", "),
        config.db.display(),
        executors.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>().join(", ")
    );

    let handle = axum_server::Handle::new();
    if let Some((start, info)) = local {
        let h = handle.clone();
        tokio::spawn(async move {
            if h.listening().await.is_some() {
                start(info);
            }
        });
    }
    let h = handle.clone();
    tokio::spawn(async move {
        let _ = tokio::signal::ctrl_c().await;
        h.graceful_shutdown(Some(std::time::Duration::from_secs(5)));
    });
    let svc = app.into_make_service();
    match &config.tls {
        Some(tls) => {
            // ring keeps the build free of a C toolchain; rustls marks it deprecated only because
            // it lacks post-quantum key exchange.
            #[allow(deprecated)]
            let _ = rustls::crypto::ring::default_provider().install_default();
            let rc = axum_server::tls_rustls::RustlsConfig::from_pem_file(&tls.cert, &tls.key)
                .await
                .context("load FORGE_TLS_CERT and FORGE_TLS_KEY")?;
            axum_server::bind_rustls(config.listen, rc)
                .handle(handle)
                .serve(svc)
                .await?;
        }
        None => axum_server::bind(config.listen).handle(handle).serve(svc).await?,
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_starter_is_created_under_the_managed_factory_root() {
        schemas::init();
        let temp = tempfile::tempdir().unwrap();
        let root = factories::absolute(temp.path());
        let db = root.join("forge.sqlite");
        let dir = local_starter_directory(&db).unwrap();
        assert_eq!(dir, root.join("factories/default"));
        assert!(validate::check(&dir).report.valid);
        let plan = dir.join("stages/plan.md");
        std::fs::write(&plan, "A local edit.").unwrap();
        assert_eq!(local_starter_directory(&db).unwrap(), dir);
        assert_eq!(std::fs::read_to_string(plan).unwrap(), "A local edit.");
    }

    #[test]
    fn switching_to_predefined_defaults_archives_config_and_preserves_factory_files() {
        let mut db = Db::open(Path::new(":memory:")).unwrap();
        let source = tempfile::tempdir().unwrap();
        let factory_file = source.path().join("factory.yaml");
        let original = "schemaVersion: '0.1'\nname: Existing factory\nrepositories: []\n";
        std::fs::write(&factory_file, original).unwrap();
        bootstrap_default(&db, source.path()).unwrap();
        db.conn_ref()
            .execute("UPDATE factories SET enabled = 0, git = '{}' WHERE id = 'default'", [])
            .unwrap();
        db.put_executor_at(Some("default"), "claude-code", &["legacy-command".into()], "test", 0)
            .unwrap();
        db.put_runner_endpoint("default", "linux", "docker", &tokens::hash("fixture-token"), "TEST")
            .unwrap();

        retire_factory_configuration(&mut db).unwrap();
        retire_factory_configuration(&mut db).unwrap();
        let row = db.factory("default").unwrap().unwrap();
        assert!(row.enabled);
        assert!(row.git.is_none());
        assert!(db.executors_in(Some("default")).unwrap().is_empty());
        assert!(!db.has_runner_endpoint("default", "linux").unwrap());
        assert_eq!(std::fs::read_to_string(factory_file).unwrap(), original);
        let legacy_count: i64 = db
            .conn_ref()
            .query_row(
                "SELECT (SELECT COUNT(*) FROM retired_factory_settings WHERE enabled = 0 AND git IS NOT NULL)
                  + (SELECT COUNT(*) FROM retired_executors WHERE factory_id = 'default')
                  + (SELECT COUNT(*) FROM retired_runner_bindings)",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(legacy_count, 3);
        assert_eq!(db.factory("default").unwrap().unwrap().source, row.source);
    }

    #[test]
    fn local_docker_runners_are_the_linux_runner_files() {
        let dir = tempfile::tempdir().unwrap();
        assert!(local_docker_runners(dir.path()).is_empty());
        let runners = dir.path().join("runners");
        std::fs::create_dir_all(&runners).unwrap();
        std::fs::write(runners.join("linux.yaml"), "platform:\n  os: linux\n").unwrap();
        std::fs::write(runners.join("arm.yaml"), "platform:\n  os: linux\n").unwrap();
        std::fs::write(runners.join("mac.yaml"), "platform:\n  os: macos\n").unwrap();
        std::fs::write(runners.join("host.yaml"), "platform:\n  os: linux\n").unwrap();
        std::fs::write(runners.join("broken.yaml"), "platform: [\n").unwrap();
        std::fs::write(runners.join("notes.md"), "os: linux\n").unwrap();
        assert_eq!(local_docker_runners(dir.path()), ["arm", "linux"]);
    }

    #[test]
    fn origins_parse_and_serialize() {
        let o = Origin::parse("https://Forge.Example.com/").unwrap();
        assert_eq!((o.host.as_str(), o.port), ("forge.example.com", 443));
        assert_eq!(o.serialize(), "https://forge.example.com");
        let o = Origin::parse("http://[::1]:8740").unwrap();
        assert_eq!((o.host.as_str(), o.port), ("[::1]", 8740));
        assert!(Origin::parse("http://x/api").is_err());
        assert!(Origin::parse("ftp://x").is_err());
    }

    #[test]
    fn config_rules() {
        let c = Config::build(None, None, None, None, None, None).unwrap();
        assert_eq!(c.api, "http://127.0.0.1:8740");
        assert!(c.allowed_hosts().contains(&("localhost".into(), 8740)));
        assert!(Config::build(Some("0.0.0.0:8740"), None, None, None, None, None).is_err());
        assert!(Config::build(Some("0.0.0.0:8740"), Some("https://f.example"), None, None, None, None).is_err());
        let c = Config::build(
            Some("0.0.0.0:8740"),
            Some("https://f.example"),
            None,
            None,
            Some("c"),
            Some("k"),
        )
        .unwrap();
        assert_eq!(c.allowed_hosts(), vec![("f.example".to_string(), 443)]);
        assert!(Config::build(None, None, None, None, Some("c"), None).is_err());
        assert!(Config::build(None, Some("https://127.0.0.1:8740"), None, None, None, None).is_err());
    }

    #[test]
    fn ingress_hosts_parse_and_stay_off_the_other_hosts() {
        let c = Config::build(None, None, None, None, None, None)
            .unwrap()
            .with_ingress_hosts(" Hooks.Example , tunnel.example:8443,,hooks.example")
            .unwrap();
        assert_eq!(
            c.ingress_hosts,
            vec![("hooks.example".to_string(), 80), ("tunnel.example".to_string(), 8443)]
        );
        assert!(!c.allowed_hosts().iter().any(|(h, _)| h == "hooks.example"));
        let c = Config::build(None, None, None, None, None, None).unwrap();
        assert!(c.clone().with_ingress_hosts("https://hooks.example").is_err());
        assert!(c.clone().with_ingress_hosts("hooks.example/path").is_err());
        assert!(c.with_ingress_hosts("hooks.example:port").is_err());
    }

    #[test]
    fn intake_routes_are_the_two_sender_posts() {
        for path in [
            "/factories/default/webhooks/sentry",
            "/factories/f1/providers/github/events",
        ] {
            assert!(is_intake_route(&Method::POST, path), "{path}");
            assert!(!is_intake_route(&Method::GET, path), "{path}");
        }
        for path in [
            "/factories/default/webhooks",
            "/factories/default/webhooks/sentry/x",
            "/factories//webhooks/sentry",
            "/factories/default/providers/github/events/1",
            "/factories/default/deliveries",
            "/factories/default/runs",
        ] {
            assert!(!is_intake_route(&Method::POST, path), "{path}");
        }
    }

    #[test]
    fn every_handler_names_a_documented_operation() {
        for id in handlers().keys() {
            let op = api_doc::operation(id).unwrap_or_else(|| panic!("{id} is not in the document"));
            assert!(api_doc::built(op.phase), "{id} is registered before its phase");
        }
        for op in api_doc::operations() {
            if api_doc::built(op.phase) {
                assert!(
                    handlers().contains_key(op.id.as_str()),
                    "{} has landed but has no handler",
                    op.id
                );
            }
        }
    }
}
