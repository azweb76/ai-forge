//! Code hosts and repository targets (phase 10).
//!
//! A code host is a forge-wide row in `code_hosts`: its kind, API and clone URLs, how Forge
//! authenticates to it, and where forks go. `github.com`, `gitlab.com` and `bitbucket.org` exist
//! from the first start with no credential. Operators can register other hosts. The HTTP calls
//! are in [`crate::codehost`].

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The kinds of code host Forge knows.
pub const KINDS: [&str; 5] = ["github", "gitlab", "bitbucket", "gitea", "git"];

/// How Forge authenticates to a host. Secret names only: values stay in the server's environment.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Auth {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github_app: Option<GithubApp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<TokenAuth>,
    /// The bot user's token that opens pull requests from forks (GitHub needs a user identity
    /// for a pull request into a repository where the app is not installed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_request_user: Option<TokenAuth>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct GithubApp {
    pub app_id: u64,
    pub private_key_secret_name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TokenAuth {
    pub secret_name: String,
    /// The user name git sends with the token. Defaults by kind (`x-access-token` on GitHub,
    /// `oauth2` on GitLab, `x-token-auth` on Bitbucket, the token itself on Gitea).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
}

/// Who commits made by Forge are authored by.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Author {
    pub name: String,
    pub email: String,
}

/// A host as `putCodeHost` takes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct HostSpec {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_url: Option<String>,
    /// A template with `{owner}` and `{name}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clone_url: Option<String>,
    #[serde(default)]
    pub auth: Auth,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fork_namespace: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<Author>,
}

/// A host with its name and where it came from.
#[derive(Debug, Clone, PartialEq)]
pub struct Host {
    pub host: String,
    pub spec: HostSpec,
    /// `registry`, `builtin` or `forgeHosts`.
    pub source: &'static str,
}

impl Host {
    pub fn kind(&self) -> &str {
        &self.spec.kind
    }

    pub fn api_url(&self) -> String {
        if let Some(u) = &self.spec.api_url {
            return u.trim_end_matches('/').to_string();
        }
        match (self.spec.kind.as_str(), self.host.as_str()) {
            ("github", "github.com") => "https://api.github.com".into(),
            ("github", h) => format!("https://{h}/api/v3"),
            ("gitlab", h) => format!("https://{h}/api/v4"),
            ("bitbucket", "bitbucket.org") => "https://api.bitbucket.org/2.0".into(),
            ("bitbucket", h) => format!("https://{h}/rest/api/1.0"),
            ("gitea", h) => format!("https://{h}/api/v1"),
            (_, h) => format!("https://{h}"),
        }
    }

    pub fn clone_template(&self) -> String {
        self.spec
            .clone_url
            .clone()
            .unwrap_or_else(|| format!("https://{}/{{owner}}/{{name}}.git", self.host))
    }

    pub fn clone_url(&self, owner: &str, name: &str) -> String {
        self.clone_template().replace("{owner}", owner).replace("{name}", name)
    }

    /// Whether Forge holds any credential that can write here.
    pub fn can_write(&self) -> bool {
        self.spec.auth.github_app.is_some() || self.spec.auth.token.is_some()
    }

    /// Whether the host has a pull request API.
    pub fn has_pull_requests(&self) -> bool {
        self.spec.kind != "git"
    }

    /// The user name git sends with a token on this host.
    pub fn git_username(&self, t: Option<&TokenAuth>) -> String {
        if let Some(u) = t.and_then(|t| t.username.clone()) {
            return u;
        }
        match self.spec.kind.as_str() {
            "gitlab" => "oauth2".into(),
            "bitbucket" => "x-token-auth".into(),
            "gitea" => "forge".into(),
            _ => "x-access-token".into(),
        }
    }

    /// The view `listCodeHosts` returns: secret names, never values.
    pub fn view(&self) -> Value {
        let a = &self.spec.auth;
        let method = if a.github_app.is_some() {
            "githubApp"
        } else if a.token.is_some() {
            "token"
        } else {
            "none"
        };
        let mut v = json!({
            "host": self.host,
            "kind": self.spec.kind,
            "apiUrl": self.api_url(),
            "cloneUrl": self.clone_template(),
            "auth": serde_json::to_value(a).unwrap_or(json!({})),
            "authMethod": method,
            "source": self.source,
            "pullRequests": self.has_pull_requests(),
        });
        if let Some(f) = &self.spec.fork_namespace {
            v["forkNamespace"] = json!(f);
        }
        if let Some(au) = &self.spec.author {
            v["author"] = serde_json::to_value(au).unwrap_or(Value::Null);
        }
        v
    }
}

/// The hosts that exist with no row.
pub fn builtin() -> Vec<Host> {
    [
        ("github.com", "github"),
        ("gitlab.com", "gitlab"),
        ("bitbucket.org", "bitbucket"),
    ]
    .into_iter()
    .map(|(h, k)| Host {
        host: h.into(),
        spec: HostSpec {
            kind: k.into(),
            api_url: None,
            clone_url: None,
            auth: Auth::default(),
            fork_namespace: None,
            author: None,
        },
        source: "builtin",
    })
    .collect()
}

/// A host name: lower-case letters, digits, `.`, `-`, and an optional `:port`.
pub fn host_name_ok(h: &str) -> bool {
    let (name, port) = match h.rsplit_once(':') {
        Some((n, p)) => (n, Some(p)),
        None => (h, None),
    };
    !name.is_empty()
        && name.len() <= 253
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-')
        && !name.starts_with(['.', '-'])
        && port.is_none_or(|p| !p.is_empty() && p.len() <= 5 && p.chars().all(|c| c.is_ascii_digit()))
}

/// Checks a host spec as `putCodeHost` gets it. Returns the problems.
pub fn check_spec(host: &str, spec: &HostSpec) -> Vec<String> {
    let mut bad = Vec::new();
    if !host_name_ok(host) {
        bad.push(format!(
            "`{host}` is not a host name: use lower-case letters, digits, `.` and `-`"
        ));
    }
    if !KINDS.contains(&spec.kind.as_str()) {
        bad.push(format!("kind must be one of {}", KINDS.join(", ")));
    }
    for (k, u) in [("apiUrl", &spec.api_url), ("cloneUrl", &spec.clone_url)] {
        if let Some(u) = u {
            let loopback =
                u.starts_with("http://127.0.0.1") || u.starts_with("http://localhost") || u.starts_with("http://[::1]");
            let file = k == "cloneUrl" && u.starts_with("file://");
            if !(u.starts_with("https://") || loopback || file || (k == "cloneUrl" && u.starts_with("ssh://"))) {
                bad.push(format!("{k} must be https (http only on a loopback host)"));
            }
        }
    }
    if let Some(c) = &spec.clone_url
        && !(c.contains("{owner}") && c.contains("{name}"))
    {
        bad.push("cloneUrl must contain {owner} and {name}".into());
    }
    let secret_ok = |n: &str| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if let Some(a) = &spec.auth.github_app {
        if spec.kind != "github" {
            bad.push("auth.githubApp is only for kind github".into());
        }
        if !secret_ok(&a.private_key_secret_name) {
            bad.push("auth.githubApp.privateKeySecretName must be an environment variable name".into());
        }
    }
    if spec.auth.github_app.is_some() && spec.auth.token.is_some() {
        bad.push("set auth.githubApp or auth.token, not both".into());
    }
    for (k, t) in [
        ("token", &spec.auth.token),
        ("pullRequestUser", &spec.auth.pull_request_user),
    ] {
        if let Some(t) = t
            && !secret_ok(&t.secret_name)
        {
            bad.push(format!("auth.{k}.secretName must be an environment variable name"));
        }
    }
    if let Some(ns) = &spec.fork_namespace {
        if ns.trim().is_empty() || ns.contains(char::is_whitespace) {
            bad.push("forkNamespace must be an organization, group or user name".into());
        }
        if spec.kind == "git" {
            bad.push("a `git` host has no fork API; leave forkNamespace out".into());
        }
        if spec.kind == "github" && spec.auth.pull_request_user.is_none() {
            bad.push(
                "forkNamespace on GitHub needs auth.pullRequestUser: a bot user's classic token (public_repo scope), \
                 because an app installation token cannot open a pull request into a repository where the app is not installed"
                    .into(),
            );
        }
    }
    bad
}

/// Every registered host and any built-in host that has no override.
pub fn all(conn: &Connection) -> rusqlite::Result<Vec<Host>> {
    let mut out: Vec<Host> = Vec::new();
    let mut st = conn.prepare("SELECT host, spec FROM code_hosts ORDER BY host")?;
    let rows: Vec<(String, String)> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    for (host, spec) in rows {
        if let Ok(spec) = serde_json::from_str::<HostSpec>(&spec) {
            out.push(Host {
                host,
                spec,
                source: "registry",
            });
        }
    }
    for b in builtin() {
        if !out.iter().any(|h| h.host == b.host) {
            out.push(b);
        }
    }
    Ok(out)
}

pub fn find(conn: &Connection, host: &str) -> rusqlite::Result<Option<Host>> {
    Ok(all(conn)?.into_iter().find(|h| h.host == host))
}

pub fn put(conn: &Connection, host: &str, spec: &HostSpec, now: i64) -> rusqlite::Result<bool> {
    let existed: bool = conn
        .query_row("SELECT 1 FROM code_hosts WHERE host = ?1", [host], |_| Ok(()))
        .optional()?
        .is_some();
    conn.execute(
        "INSERT INTO code_hosts (host, spec, created_at, updated_at) VALUES (?1, ?2, ?3, ?3)
         ON CONFLICT(host) DO UPDATE SET spec = excluded.spec, updated_at = excluded.updated_at",
        params![host, serde_json::to_string(spec).expect("spec serialises"), now],
    )?;
    Ok(!existed)
}

/// The host a `codeForge` name stands for: the three built-in names map to their hosts, and
/// anything else is taken as a host name.
pub fn host_for_forge(code_forge: &str) -> String {
    match code_forge {
        "github" => "github.com".into(),
        "gitlab" => "gitlab.com".into(),
        "bitbucket" => "bitbucket.org".into(),
        other => other.to_ascii_lowercase(),
    }
}

pub fn default_code_forge(factory: &Value) -> &str {
    factory["codeForges"]
        .as_array()
        .and_then(|hosts| hosts.first())
        .and_then(Value::as_str)
        .unwrap_or("github")
}

/// The factory file is the source of repository access. The tuple holds code forge, owner,
/// repository name, and whether checkout is deferred.
pub fn listed_repositories(factory: &Value) -> Vec<(String, String, String, bool)> {
    factory["repositories"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|repo| {
            Some((
                repo["codeForge"]
                    .as_str()
                    .unwrap_or_else(|| default_code_forge(factory))
                    .into(),
                repo["owner"].as_str()?.into(),
                repo["name"].as_str()?.into(),
                repo["deferred"].as_bool().unwrap_or(false),
            ))
        })
        .collect()
}

// ---- naming a repository ------------------------------------------------------------------

/// A repository by host, owner and name. `owner` may hold `/` for GitLab subgroups.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RepoId {
    pub host: String,
    pub owner: String,
    pub name: String,
}

impl RepoId {
    pub fn path(&self) -> String {
        format!("{}/{}/{}", self.host, self.owner, self.name)
    }

    pub fn full_name(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }
}

fn segment_ok(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Parses `host/owner/name` (with `owner` of one or more segments), as a policy, a label or a
/// URL path names it. A trailing `.git` is dropped.
pub fn parse_path(s: &str) -> Result<RepoId, String> {
    let s = s.trim().trim_end_matches('/');
    let s = s.strip_suffix(".git").unwrap_or(s);
    let parts: Vec<&str> = s.split('/').collect();
    if parts.len() < 3 {
        return Err(format!("`{s}` is not host/owner/name"));
    }
    let host = parts[0].to_ascii_lowercase();
    if !host_name_ok(&host) {
        return Err(format!("`{}` is not a host name", parts[0]));
    }
    if let Some(bad) = parts[1..].iter().find(|p| !segment_ok(p)) {
        return Err(format!("`{bad}` is not a plain owner or repository name"));
    }
    Ok(RepoId {
        host,
        owner: parts[1..parts.len() - 1].join("/"),
        name: parts[parts.len() - 1].to_string(),
    })
}

/// Parses a repository URL: `https://host/owner/name[.git]`, `ssh://git@host/owner/name.git` or
/// `git@host:owner/name.git`.
pub fn parse_url(url: &str) -> Result<RepoId, String> {
    let u = url.trim();
    let rest = if let Some(r) = u.strip_prefix("https://").or_else(|| u.strip_prefix("http://")) {
        r.to_string()
    } else if let Some(r) = u.strip_prefix("ssh://") {
        r.split_once('@').map(|(_, r)| r).unwrap_or(r).to_string()
    } else if let Some(r) = u.strip_prefix("git@") {
        r.replacen(':', "/", 1)
    } else {
        return Err(format!("`{u}` is not an https or ssh repository URL"));
    };
    if rest.contains(['?', '#', '@']) {
        return Err(format!(
            "`{u}` has a query, fragment or user name; give the plain repository URL"
        ));
    }
    // GitLab web URLs end in `/-/...`; keep what comes before.
    let rest = rest.split("/-/").next().unwrap_or(&rest);
    parse_path(rest)
}

/// A repository as `createRun`, an automation or a delivery names it.
#[derive(Debug, Clone, Deserialize, Default)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Target {
    #[serde(default)]
    pub owner: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub code_forge: Option<String>,
    #[serde(default)]
    pub host: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    /// The branch the pull request targets. Defaults to the repository's default branch.
    #[serde(default)]
    pub base: Option<String>,
}

// ---- patterns and policy ------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteMode {
    Direct,
    Fork,
    Auto,
}

impl WriteMode {
    pub fn as_str(self) -> &'static str {
        match self {
            WriteMode::Direct => "direct",
            WriteMode::Fork => "fork",
            WriteMode::Auto => "auto",
        }
    }
}

pub fn branch_prefix_ok(p: &str) -> bool {
    !p.is_empty()
        && p.len() <= 100
        && p.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '/' | '.'))
        && !p.starts_with(['/', '.', '-'])
        && !p.contains("..")
        && !p.contains("//")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(s: &str) -> RepoId {
        parse_path(s).unwrap()
    }

    #[test]
    fn urls_and_paths() {
        assert_eq!(
            parse_url("https://github.com/someone/tool").unwrap(),
            r("github.com/someone/tool")
        );
        assert_eq!(
            parse_url("https://github.com/someone/tool.git").unwrap(),
            r("github.com/someone/tool")
        );
        let g = parse_url("https://git.example.com/group/sub/tool.git").unwrap();
        assert_eq!((g.owner.as_str(), g.name.as_str()), ("group/sub", "tool"));
        assert_eq!(parse_url("git@github.com:a/b.git").unwrap(), r("github.com/a/b"));
        assert_eq!(
            parse_url("https://gitlab.com/g/p/-/tree/main").unwrap(),
            r("gitlab.com/g/p")
        );
        assert!(parse_url("https://github.com/only").is_err());
        assert!(parse_url("https://user@github.com/a/b").is_err());
        assert!(parse_url("file:///tmp/a/b").is_err());
        assert!(parse_path("github.com/../b").is_err());
    }

    #[test]
    fn hosts_check() {
        let spec: HostSpec = serde_json::from_value(json!({
            "kind": "github", "forkNamespace": "bot",
            "auth": { "githubApp": { "appId": 1, "privateKeySecretName": "KEY" } }
        }))
        .unwrap();
        assert!(check_spec("github.com", &spec)[0].contains("pullRequestUser"));
        assert!(!host_name_ok("Git.Example.com"));
        assert!(host_name_ok("git.example.com:8443"));
    }
}
