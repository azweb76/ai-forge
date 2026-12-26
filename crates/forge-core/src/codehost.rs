//! Calls to code hosts' APIs (phase 10): session credentials, forks, pull requests.
//!
//! Every function takes the host row and a way to read secrets from the server's environment.
//! Nothing here touches the database, so the caller makes these calls outside a transaction.
//! Tokens are returned to the caller and never logged or stored.

use crate::hosts::{Host, RepoId, TokenAuth};
use base64::Engine;
use serde_json::{Value, json};
use std::time::Duration;

pub type Secrets<'a> = &'a (dyn Fn(&str) -> Option<String> + Send + Sync);

/// An HTTP client for code hosts. One per server.
pub fn client() -> reqwest::Client {
    client_builder().build().expect("the HTTP client builds")
}

pub(crate) fn client_builder() -> reqwest::ClientBuilder {
    // ring keeps the build free of a C toolchain (see server.rs).
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .user_agent("forge-factory")
}

/// What a session may do in a repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Read,
    /// Push the contribution branch.
    Write,
    /// Push and open pull requests: `contribute: agent`.
    Agent,
}

/// A credential for one repository.
#[derive(Debug, Clone)]
pub struct Minted {
    pub username: String,
    pub token: String,
    pub expires_at: Option<String>,
    /// `githubApp` or `token`.
    pub method: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequest {
    pub number: i64,
    pub url: String,
    /// `open`, `merged` or `closed`.
    pub state: String,
    pub changes_requested: bool,
}

/// Why a pull request was not opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrError {
    /// The branch has no commits ahead of the base.
    NoCommits,
    Failed(String),
}

impl From<String> for PrError {
    fn from(s: String) -> PrError {
        PrError::Failed(s)
    }
}

pub struct Api<'a> {
    pub http: &'a reqwest::Client,
    pub host: &'a Host,
    pub secrets: Secrets<'a>,
}

#[derive(Clone)]
enum Cred {
    None,
    Bearer(String),
    /// Gitea's `Authorization: token ...`.
    Token(String),
}

fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Each `/`-separated part encoded, for a branch name in a path.
fn enc_path(s: &str) -> String {
    s.split('/').map(enc).collect::<Vec<_>>().join("/")
}

fn pem_der(pem: &str) -> Option<(bool, Vec<u8>)> {
    let pkcs1 = pem.contains("BEGIN RSA PRIVATE KEY");
    let body: String = pem.lines().filter(|l| !l.starts_with("-----")).map(str::trim).collect();
    let der = base64::engine::general_purpose::STANDARD.decode(body).ok()?;
    Some((pkcs1, der))
}

/// A GitHub App JWT, valid for nine minutes, signed with the app's private key (PEM, PKCS#1 or
/// PKCS#8).
pub fn github_app_jwt(app_id: u64, pem: &str, now_s: i64) -> Result<String, String> {
    use ring::signature::{RSA_PKCS1_SHA256, RsaKeyPair};
    let (pkcs1, der) = pem_der(pem).ok_or("the app's private key is not PEM")?;
    let key = if pkcs1 {
        RsaKeyPair::from_der(&der)
    } else {
        RsaKeyPair::from_pkcs8(&der)
    }
    .map_err(|e| format!("the app's private key is not an RSA key: {e}"))?;
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let header = b64.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
    let claims = b64.encode(json!({ "iat": now_s - 60, "exp": now_s + 540, "iss": app_id.to_string() }).to_string());
    let input = format!("{header}.{claims}");
    let mut sig = vec![0u8; key.public().modulus_len()];
    key.sign(
        &RSA_PKCS1_SHA256,
        &ring::rand::SystemRandom::new(),
        input.as_bytes(),
        &mut sig,
    )
    .map_err(|_| "signing the app JWT failed".to_string())?;
    Ok(format!("{input}.{}", b64.encode(sig)))
}

fn now_s() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn message(v: &Value) -> String {
    v.get("message")
        .or_else(|| v.pointer("/error/message"))
        .or_else(|| v.get("error"))
        .map(|m| m.as_str().map(str::to_string).unwrap_or_else(|| m.to_string()))
        .unwrap_or_else(|| crate::runs::truncate(&v.to_string(), 300))
}

impl Api<'_> {
    fn api(&self) -> String {
        self.host.api_url()
    }

    fn secret(&self, name: &str) -> Result<String, String> {
        (self.secrets)(name).filter(|v| !v.trim().is_empty()).ok_or_else(|| {
            format!(
                "the secret `{name}` that code host {} names is not set in forge serve's environment",
                self.host.host
            )
        })
    }

    fn token_cred(&self, t: &TokenAuth) -> Result<Cred, String> {
        let v = self.secret(&t.secret_name)?;
        Ok(if self.host.kind() == "gitea" {
            Cred::Token(v)
        } else {
            Cred::Bearer(v)
        })
    }

    async fn call(
        &self,
        method: reqwest::Method,
        url: &str,
        cred: &Cred,
        body: Option<Value>,
    ) -> Result<(u16, Value), String> {
        let mut rb = self.http.request(method.clone(), url);
        rb = match cred {
            Cred::None => rb,
            Cred::Bearer(t) => rb.bearer_auth(t),
            Cred::Token(t) => rb.header("Authorization", format!("token {t}")),
        };
        if self.host.kind() == "github" {
            rb = rb
                .header("Accept", "application/vnd.github+json")
                .header("X-GitHub-Api-Version", "2022-11-28");
        }
        if let Some(b) = body {
            rb = rb.json(&b);
        }
        let resp = rb
            .send()
            .await
            .map_err(|e| format!("{} {url}: {}", method, e.without_url()))?;
        let status = resp.status().as_u16();
        let text = resp.text().await.unwrap_or_default();
        let v = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or(Value::String(text))
        };
        Ok((status, v))
    }

    async fn ok(&self, method: reqwest::Method, url: &str, cred: &Cred, body: Option<Value>) -> Result<Value, String> {
        let (st, v) = self.call(method.clone(), url, cred, body).await?;
        if (200..300).contains(&st) {
            Ok(v)
        } else {
            Err(format!("{} {} answered {st}: {}", method, url, message(&v)))
        }
    }

    // ---- GitHub App ----------------------------------------------------------------------

    fn app_jwt(&self) -> Result<Option<Cred>, String> {
        let Some(app) = &self.host.spec.auth.github_app else {
            return Ok(None);
        };
        let pem = self.secret(&app.private_key_secret_name)?;
        Ok(Some(Cred::Bearer(github_app_jwt(app.app_id, &pem, now_s())?)))
    }

    /// The app's installation for a repository's owner, or `None` when it is not installed.
    async fn installation(&self, repo: &RepoId) -> Result<Option<i64>, String> {
        let Some(jwt) = self.app_jwt()? else {
            return Ok(None);
        };
        let url = format!("{}/repos/{}/{}/installation", self.api(), repo.owner, repo.name);
        let (st, v) = self.call(reqwest::Method::GET, &url, &jwt, None).await?;
        match st {
            200 => Ok(v.get("id").and_then(Value::as_i64)),
            404 => Ok(None),
            _ => Err(format!("GET {url} answered {st}: {}", message(&v))),
        }
    }

    async fn installation_token(&self, repo: &RepoId, access: Access) -> Result<Option<Minted>, String> {
        let Some(id) = self.installation(repo).await? else {
            return Ok(None);
        };
        let jwt = self.app_jwt()?.expect("checked by installation");
        let perms = match access {
            Access::Read => json!({ "contents": "read", "metadata": "read" }),
            Access::Write => json!({ "contents": "write", "metadata": "read" }),
            Access::Agent => json!({ "contents": "write", "metadata": "read", "pull_requests": "write" }),
        };
        let url = format!("{}/app/installations/{id}/access_tokens", self.api());
        let v = self
            .ok(
                reqwest::Method::POST,
                &url,
                &jwt,
                Some(json!({ "repositories": [repo.name], "permissions": perms })),
            )
            .await?;
        let token = v
            .get("token")
            .and_then(Value::as_str)
            .ok_or("GitHub returned no installation token")?;
        Ok(Some(Minted {
            username: "x-access-token".into(),
            token: token.to_string(),
            expires_at: v.get("expires_at").and_then(Value::as_str).map(str::to_string),
            method: "githubApp",
        }))
    }

    /// A credential for one repository with `access`, or `None` when the host has none that
    /// reaches it.
    pub async fn session_token(&self, repo: &RepoId, access: Access) -> Result<Option<Minted>, String> {
        if self.host.spec.auth.github_app.is_some() {
            return self.installation_token(repo, access).await;
        }
        match &self.host.spec.auth.token {
            Some(t) => Ok(Some(Minted {
                username: self.host.git_username(Some(t)),
                token: self.secret(&t.secret_name)?,
                expires_at: None,
                method: "token",
            })),
            None => Ok(None),
        }
    }

    /// The credential the API calls for `repo` use: an installation token, the host token, or
    /// none.
    async fn api_cred(&self, repo: &RepoId) -> Result<Cred, String> {
        if self.host.spec.auth.github_app.is_some() {
            return Ok(match self.installation_token(repo, Access::Agent).await? {
                Some(m) => Cred::Bearer(m.token),
                None => Cred::None,
            });
        }
        match &self.host.spec.auth.token {
            Some(t) => self.token_cred(t),
            None => Ok(Cred::None),
        }
    }

    /// The bot user's credential for pull requests from forks, else the host's.
    async fn pr_user_cred(&self, target: &RepoId) -> Result<Cred, String> {
        match &self.host.spec.auth.pull_request_user {
            Some(t) => self.token_cred(t),
            None => self.api_cred(target).await,
        }
    }

    // ---- repositories ----------------------------------------------------------------------

    fn repo_url(&self, r: &RepoId) -> String {
        match self.host.kind() {
            "gitlab" => format!("{}/projects/{}", self.api(), enc(&r.full_name())),
            "bitbucket" => format!("{}/repositories/{}/{}", self.api(), r.owner, r.name),
            _ => format!("{}/repos/{}/{}", self.api(), r.owner, r.name),
        }
    }

    /// The repository's default branch, and whether Forge's credential can push to it.
    pub async fn repo(&self, r: &RepoId) -> Result<(String, bool), String> {
        if self.host.kind() == "git" {
            return Ok(("main".into(), self.host.can_write()));
        }
        let cred = self.api_cred(r).await?;
        let v = self.ok(reqwest::Method::GET, &self.repo_url(r), &cred, None).await?;
        let default = match self.host.kind() {
            "bitbucket" => v.pointer("/mainbranch/name"),
            _ => v.get("default_branch"),
        }
        .and_then(Value::as_str)
        .unwrap_or("main")
        .to_string();
        let can_write = match (self.host.kind(), &cred) {
            (_, Cred::None) => false,
            ("github", _) if self.host.spec.auth.github_app.is_some() => true,
            ("github" | "gitea", _) => v.pointer("/permissions/push").and_then(Value::as_bool).unwrap_or(false),
            ("gitlab", _) => {
                let level = |p: &str| v.pointer(p).and_then(Value::as_i64).unwrap_or(0);
                level("/permissions/project_access/access_level").max(level("/permissions/group_access/access_level"))
                    >= 30
            }
            _ => true,
        };
        Ok((default, can_write))
    }

    /// A file at the default branch, or `None` when there is none. Used for
    /// `.forge/contribute.yaml`.
    pub async fn read_file(&self, r: &RepoId, path: &str) -> Result<Option<String>, String> {
        let cred = self.api_cred(r).await.unwrap_or(Cred::None);
        let url = match self.host.kind() {
            "github" => format!("{}/contents/{}", self.repo_url(r), enc_path(path)),
            "gitlab" => format!("{}/repository/files/{}/raw?ref=HEAD", self.repo_url(r), enc(path)),
            "bitbucket" => format!("{}/src/HEAD/{}", self.repo_url(r), enc_path(path)),
            "gitea" => format!("{}/raw/{}", self.repo_url(r), enc_path(path)),
            _ => return Ok(None),
        };
        let (st, v) = self.call(reqwest::Method::GET, &url, &cred, None).await?;
        match st {
            200 => Ok(Some(match v {
                Value::String(s) => s,
                Value::Object(ref o) if o.get("encoding").and_then(Value::as_str) == Some("base64") => {
                    let raw: String = o
                        .get("content")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .chars()
                        .filter(|c| !c.is_whitespace())
                        .collect();
                    String::from_utf8_lossy(
                        &base64::engine::general_purpose::STANDARD
                            .decode(raw)
                            .unwrap_or_default(),
                    )
                    .into_owned()
                }
                other => other.to_string(),
            })),
            404 => Ok(None),
            _ => Err(format!("GET {url} answered {st}: {}", message(&v))),
        }
    }

    /// Forks `target` into the host's `forkNamespace`, or finds the fork that is there, and
    /// syncs its default branch. Returns the fork.
    pub async fn ensure_fork(&self, target: &RepoId) -> Result<RepoId, String> {
        let ns = self.host.spec.fork_namespace.clone().ok_or_else(|| {
            format!(
                "code host {} has no forkNamespace, so Forge cannot fork {}",
                self.host.host,
                target.path()
            )
        })?;
        let fork = RepoId {
            host: target.host.clone(),
            owner: ns.clone(),
            name: target.name.clone(),
        };
        let cred = self.pr_user_cred(target).await?;
        let (st, _) = self
            .call(reqwest::Method::GET, &self.repo_url(&fork), &cred, None)
            .await?;
        if st == 404 {
            let (url, body) = match self.host.kind() {
                "github" => {
                    let org = self.is_org(&ns, &cred).await?;
                    let mut b = json!({ "default_branch_only": true });
                    if org {
                        b["organization"] = json!(ns);
                    }
                    (format!("{}/forks", self.repo_url(target)), b)
                }
                "gitea" => (
                    format!("{}/forks", self.repo_url(target)),
                    json!({ "organization": ns }),
                ),
                "gitlab" => (
                    format!("{}/fork", self.repo_url(target)),
                    json!({ "namespace_path": ns }),
                ),
                "bitbucket" => (
                    format!("{}/forks", self.repo_url(target)),
                    json!({ "workspace": { "slug": ns } }),
                ),
                k => return Err(format!("a `{k}` host has no fork API")),
            };
            self.ok(reqwest::Method::POST, &url, &cred, Some(body)).await?;
            // Forks are made in the background; wait until the fork answers.
            for _ in 0..20 {
                let (st, _) = self
                    .call(reqwest::Method::GET, &self.repo_url(&fork), &cred, None)
                    .await?;
                if st == 200 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        } else if st == 200 && self.host.kind() == "github" {
            let (default, _) = self.repo(target).await.unwrap_or(("main".into(), false));
            let _ = self
                .call(
                    reqwest::Method::POST,
                    &format!("{}/merge-upstream", self.repo_url(&fork)),
                    &cred,
                    Some(json!({ "branch": default })),
                )
                .await;
        }
        Ok(fork)
    }

    async fn is_org(&self, name: &str, cred: &Cred) -> Result<bool, String> {
        let (st, v) = self
            .call(
                reqwest::Method::GET,
                &format!("{}/users/{name}", self.api()),
                cred,
                None,
            )
            .await?;
        Ok(st == 200 && v.get("type").and_then(Value::as_str) == Some("Organization"))
    }

    /// The credential that pushes to `head` (the target, or a fork in `forkNamespace`).
    pub async fn push_token(&self, head: &RepoId, access: Access) -> Result<Option<Minted>, String> {
        self.session_token(head, access).await
    }

    // ---- pull requests --------------------------------------------------------------------

    /// Opens a pull request from `head`'s `branch` to `target`'s `base`, or updates the open one
    /// for that branch. Returns it and whether it was opened now.
    #[allow(clippy::too_many_arguments)]
    pub async fn open_or_update(
        &self,
        target: &RepoId,
        head: &RepoId,
        branch: &str,
        base: &str,
        title: &str,
        body: &str,
        draft: bool,
        labels: &[String],
        reviewers: &[String],
    ) -> Result<(PullRequest, bool), PrError> {
        let fork = head != target;
        let cred = if fork {
            self.pr_user_cred(target).await?
        } else {
            self.api_cred(target).await?
        };
        if matches!(cred, Cred::None) {
            return Err(PrError::Failed(format!(
                "code host {} has no credential that can open a pull request in {}",
                self.host.host,
                target.path()
            )));
        }
        let api = self.repo_url(target);
        match self.host.kind() {
            "github" | "gitea" => {
                let head_ref = if fork {
                    format!("{}:{branch}", head.owner)
                } else {
                    branch.to_string()
                };
                let existing = if self.host.kind() == "github" {
                    let url = format!(
                        "{api}/pulls?state=open&head={}",
                        enc(&format!("{}:{branch}", head.owner))
                    );
                    self.ok(reqwest::Method::GET, &url, &cred, None).await?
                } else {
                    let url = format!("{api}/pulls?state=open&limit=50");
                    let all = self.ok(reqwest::Method::GET, &url, &cred, None).await?;
                    Value::Array(
                        all.as_array()
                            .into_iter()
                            .flatten()
                            .filter(|p| {
                                p.pointer("/head/ref").and_then(Value::as_str) == Some(branch)
                                    && p.pointer("/head/repo/owner/login")
                                        .and_then(Value::as_str)
                                        .is_none_or(|o| o == head.owner)
                            })
                            .cloned()
                            .collect(),
                    )
                };
                if let Some(p) = existing.as_array().and_then(|a| a.first()) {
                    let n = p.get("number").and_then(Value::as_i64).unwrap_or(0);
                    let v = self
                        .ok(
                            reqwest::Method::PATCH,
                            &format!("{api}/pulls/{n}"),
                            &cred,
                            Some(json!({ "title": title, "body": body })),
                        )
                        .await?;
                    return Ok((self.pr_of(&v), false));
                }
                if self.host.kind() == "github" {
                    let cmp = format!(
                        "{api}/compare/{}...{}",
                        enc(base),
                        enc(&format!("{}:{branch}", head.owner))
                    );
                    if let Ok(v) = self.ok(reqwest::Method::GET, &cmp, &cred, None).await
                        && v.get("ahead_by").and_then(Value::as_i64) == Some(0)
                    {
                        return Err(PrError::NoCommits);
                    }
                }
                let mut b = json!({ "title": title, "body": body, "head": head_ref, "base": base });
                if self.host.kind() == "github" {
                    b["draft"] = json!(draft);
                    b["maintainer_can_modify"] = json!(true);
                }
                let (st, v) = self
                    .call(reqwest::Method::POST, &format!("{api}/pulls"), &cred, Some(b))
                    .await?;
                if st == 422 && message(&v).to_lowercase().contains("no commits") {
                    return Err(PrError::NoCommits);
                }
                if !(200..300).contains(&st) {
                    return Err(PrError::Failed(format!(
                        "POST {api}/pulls answered {st}: {}",
                        message(&v)
                    )));
                }
                let pr = self.pr_of(&v);
                if !labels.is_empty() {
                    let _ = self
                        .call(
                            reqwest::Method::POST,
                            &format!("{api}/issues/{}/labels", pr.number),
                            &cred,
                            Some(json!({ "labels": labels })),
                        )
                        .await;
                }
                if !reviewers.is_empty() && self.host.kind() == "github" {
                    let _ = self
                        .call(
                            reqwest::Method::POST,
                            &format!("{api}/pulls/{}/requested_reviewers", pr.number),
                            &cred,
                            Some(json!({ "reviewers": reviewers })),
                        )
                        .await;
                }
                Ok((pr, true))
            }
            "gitlab" => {
                let src = self.repo_url(head);
                let list = format!("{src}/merge_requests?state=opened&source_branch={}", enc(branch));
                let existing = self.ok(reqwest::Method::GET, &list, &cred, None).await?;
                if let Some(mr) = existing.as_array().and_then(|a| a.first()) {
                    let iid = mr.get("iid").and_then(Value::as_i64).unwrap_or(0);
                    let pid = mr.get("project_id").and_then(Value::as_i64).unwrap_or(0);
                    let v = self
                        .ok(
                            reqwest::Method::PUT,
                            &format!("{}/projects/{pid}/merge_requests/{iid}", self.api()),
                            &cred,
                            Some(json!({ "title": title, "description": body })),
                        )
                        .await?;
                    return Ok((self.pr_of(&v), false));
                }
                let cmp = format!("{api}/repository/compare?from={}&to={}", enc(base), enc(branch));
                if !fork
                    && let Ok(v) = self.ok(reqwest::Method::GET, &cmp, &cred, None).await
                    && v.get("commits").and_then(Value::as_array).is_some_and(Vec::is_empty)
                {
                    return Err(PrError::NoCommits);
                }
                let title = if draft {
                    format!("Draft: {title}")
                } else {
                    title.to_string()
                };
                let mut b = json!({
                    "source_branch": branch, "target_branch": base, "title": title, "description": body,
                    "remove_source_branch": true,
                });
                if !labels.is_empty() {
                    b["labels"] = json!(labels.join(","));
                }
                if fork {
                    let t = self.ok(reqwest::Method::GET, &api, &cred, None).await?;
                    b["target_project_id"] = t.get("id").cloned().unwrap_or(Value::Null);
                }
                let v = self
                    .ok(reqwest::Method::POST, &format!("{src}/merge_requests"), &cred, Some(b))
                    .await?;
                Ok((self.pr_of(&v), true))
            }
            "bitbucket" => {
                if self.host.host != "bitbucket.org" {
                    return Err(PrError::Failed(
                        "pull requests on Bitbucket Data Center are not supported yet; use a `git` host".into(),
                    ));
                }
                let q = enc(&format!("source.branch.name=\"{branch}\" AND state=\"OPEN\""));
                let existing = self
                    .ok(reqwest::Method::GET, &format!("{api}/pullrequests?q={q}"), &cred, None)
                    .await?;
                if let Some(p) = existing.get("values").and_then(Value::as_array).and_then(|a| a.first()) {
                    let id = p.get("id").and_then(Value::as_i64).unwrap_or(0);
                    let v = self
                        .ok(
                            reqwest::Method::PUT,
                            &format!("{api}/pullrequests/{id}"),
                            &cred,
                            Some(json!({ "title": title, "description": body })),
                        )
                        .await?;
                    return Ok((self.pr_of(&v), false));
                }
                let b = json!({
                    "title": title, "description": body, "close_source_branch": true,
                    "source": { "branch": { "name": branch }, "repository": { "full_name": head.full_name() } },
                    "destination": { "branch": { "name": base } },
                });
                let v = self
                    .ok(reqwest::Method::POST, &format!("{api}/pullrequests"), &cred, Some(b))
                    .await?;
                Ok((self.pr_of(&v), true))
            }
            k => Err(PrError::Failed(format!("a `{k}` host has no pull request API"))),
        }
    }

    fn pr_of(&self, v: &Value) -> PullRequest {
        let s = |p: &str| v.pointer(p).and_then(Value::as_str).unwrap_or("").to_string();
        match self.host.kind() {
            "gitlab" => PullRequest {
                number: v.get("iid").and_then(Value::as_i64).unwrap_or(0),
                url: s("/web_url"),
                state: match s("/state").as_str() {
                    "merged" => "merged",
                    "closed" => "closed",
                    _ => "open",
                }
                .into(),
                changes_requested: false,
            },
            "bitbucket" => PullRequest {
                number: v.get("id").and_then(Value::as_i64).unwrap_or(0),
                url: s("/links/html/href"),
                state: match s("/state").as_str() {
                    "MERGED" => "merged",
                    "DECLINED" | "SUPERSEDED" => "closed",
                    _ => "open",
                }
                .into(),
                changes_requested: false,
            },
            _ => PullRequest {
                number: v.get("number").and_then(Value::as_i64).unwrap_or(0),
                url: s("/html_url"),
                state: if v.get("merged").and_then(Value::as_bool).unwrap_or(false)
                    || v.get("merged_at").is_some_and(|m| !m.is_null())
                {
                    "merged".into()
                } else if s("/state") == "closed" {
                    "closed".into()
                } else {
                    "open".into()
                },
                changes_requested: false,
            },
        }
    }

    /// A pull request's state now, for hosts that send Forge no events.
    pub async fn pull_request(&self, target: &RepoId, number: i64, fork: bool) -> Result<PullRequest, String> {
        let cred = if fork {
            self.pr_user_cred(target).await?
        } else {
            self.api_cred(target).await?
        };
        let api = self.repo_url(target);
        let url = match self.host.kind() {
            "gitlab" => format!("{api}/merge_requests/{number}"),
            "bitbucket" => format!("{api}/pullrequests/{number}"),
            _ => format!("{api}/pulls/{number}"),
        };
        let v = self.ok(reqwest::Method::GET, &url, &cred, None).await?;
        let mut pr = self.pr_of(&v);
        if pr.state == "open" && self.host.kind() == "github" {
            let reviews = self
                .ok(
                    reqwest::Method::GET,
                    &format!("{url}/reviews?per_page=100"),
                    &cred,
                    None,
                )
                .await
                .unwrap_or(Value::Null);
            // A reviewer's latest decisive review counts.
            let mut latest: std::collections::BTreeMap<String, String> = Default::default();
            for r in reviews.as_array().into_iter().flatten() {
                let who = r
                    .pointer("/user/login")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let st = r.get("state").and_then(Value::as_str).unwrap_or("");
                if matches!(st, "APPROVED" | "CHANGES_REQUESTED" | "DISMISSED") {
                    latest.insert(who, st.to_string());
                }
            }
            pr.changes_requested = latest.values().any(|s| s == "CHANGES_REQUESTED");
        }
        Ok(pr)
    }

    /// Closes an open pull request without merging, for a discarded factory change.
    pub async fn close_pull_request(&self, target: &RepoId, number: i64) -> Result<(), String> {
        let cred = self.api_cred(target).await?;
        let api = self.repo_url(target);
        let (m, url, body) = match self.host.kind() {
            "gitlab" => (
                reqwest::Method::PUT,
                format!("{api}/merge_requests/{number}"),
                Some(json!({ "state_event": "close" })),
            ),
            "bitbucket" => (
                reqwest::Method::POST,
                format!("{api}/pullrequests/{number}/decline"),
                None,
            ),
            _ => (
                reqwest::Method::PATCH,
                format!("{api}/pulls/{number}"),
                Some(json!({ "state": "closed" })),
            ),
        };
        self.ok(m, &url, &cred, body).await.map(|_| ())
    }

    /// Deletes a contribution branch. Never the default branch: the caller passes Forge's own.
    pub async fn delete_branch(&self, head: &RepoId, branch: &str) -> Result<(), String> {
        let cred = match self.session_token(head, Access::Write).await? {
            Some(m) if self.host.kind() == "gitea" => Cred::Token(m.token),
            Some(m) => Cred::Bearer(m.token),
            None => match &self.host.spec.auth.pull_request_user {
                Some(t) => self.token_cred(t)?,
                None => return Err(format!("no credential can delete {branch} in {}", head.path())),
            },
        };
        let api = self.repo_url(head);
        let url = match self.host.kind() {
            "github" => format!("{api}/git/refs/heads/{}", enc_path(branch)),
            "gitlab" => format!("{api}/repository/branches/{}", enc(branch)),
            "bitbucket" => format!("{api}/refs/branches/{}", enc(branch)),
            "gitea" => format!("{api}/branches/{}", enc(branch)),
            _ => return Ok(()),
        };
        let (st, v) = self.call(reqwest::Method::DELETE, &url, &cred, None).await?;
        if (200..300).contains(&st) || st == 404 || st == 422 {
            Ok(())
        } else {
            Err(format!("DELETE {url} answered {st}: {}", message(&v)))
        }
    }

    // ---- repository search --------------------------------------------------------------

    /// Repositories on the host for the console's picker: the ones the credential reaches (an
    /// app's installations, or a token's own repositories), then the host's search for `query`,
    /// then the repository `query` names exactly (`owner/name` or a URL). `fallback` is a token
    /// to use when the host has no credential of its own (a local `forge serve` passes the
    /// user's own GitHub login). Never fails for a search the host refuses when other results
    /// came back: the refusal goes in `notes`.
    pub async fn find_repositories(
        &self,
        query: &str,
        limit: usize,
        fallback: Option<String>,
    ) -> Result<Found, String> {
        let q = query.trim();
        let mut found = Found {
            credential: "none",
            ..Found::default()
        };
        let kind = self.host.kind();
        if !matches!(kind, "github" | "gitlab" | "gitea") {
            return Err(format!(
                "code host {} is {kind}, which Forge cannot search; type the repository's owner and name instead",
                self.host.host
            ));
        }
        let auth = &self.host.spec.auth;
        let token = match &auth.token {
            Some(t) => Some(self.token_cred(t)?),
            None if auth.github_app.is_none() => fallback.map(|t| {
                found.credential = "localLogin";
                if kind == "gitea" {
                    Cred::Token(t)
                } else {
                    Cred::Bearer(t)
                }
            }),
            None => None,
        };
        if auth.github_app.is_some() {
            found.credential = "githubApp";
        } else if auth.token.is_some() {
            found.credential = "token";
        }
        // What the credential reaches.
        let mut mine: Vec<Value> = Vec::new();
        if auth.github_app.is_some() && kind == "github" {
            match self.installation_repos().await {
                Ok(list) => mine = list,
                Err(e) => found.notes.push(e),
            }
        } else if let Some(cred) = &token {
            let url = match kind {
                "github" => format!("{}/user/repos?sort=pushed&per_page=100", self.api()),
                "gitlab" => format!(
                    "{}/projects?membership=true&order_by=last_activity_at&per_page=100",
                    self.api()
                ),
                _ => format!("{}/user/repos?limit=50", self.api()),
            };
            match self.ok(reqwest::Method::GET, &url, cred, None).await {
                Ok(v) => {
                    mine = v
                        .as_array()
                        .cloned()
                        .unwrap_or_default()
                        .iter()
                        .filter_map(|r| self.found_repo(r))
                        .collect()
                }
                Err(e) => found.notes.push(e),
            }
        }
        let needle = q.to_ascii_lowercase();
        let matches = |r: &Value| {
            needle.is_empty()
                || ["owner", "name", "description"].iter().any(|k| {
                    r.get(*k)
                        .and_then(Value::as_str)
                        .is_some_and(|s| s.to_ascii_lowercase().contains(&needle))
                })
                || format!(
                    "{}/{}",
                    r["owner"].as_str().unwrap_or(""),
                    r["name"].as_str().unwrap_or("")
                )
                .to_ascii_lowercase()
                .contains(&needle)
        };
        let mut out: Vec<Value> = Vec::new();
        let push = |out: &mut Vec<Value>, r: Value| {
            if !out.iter().any(|o| o["owner"] == r["owner"] && o["name"] == r["name"]) {
                out.push(r);
            }
        };
        // The repository the query names exactly comes first.
        if let Some(id) = exact(&self.host.host, q) {
            let cred = match &token {
                Some(c) => c.clone(),
                None => self.api_cred(&id).await.unwrap_or(Cred::None),
            };
            let (st, v) = self
                .call(reqwest::Method::GET, &self.repo_url(&id), &cred, None)
                .await?;
            if st == 200 {
                if let Some(mut r) = self.found_repo(&v) {
                    if auth.github_app.is_some() && r.get("canPush").is_none() {
                        r["canPush"] = json!(self.installation(&id).await.ok().flatten().is_some());
                    }
                    push(&mut out, r);
                }
            } else if st != 404 {
                found
                    .notes
                    .push(format!("{} answered {st}: {}", id.path(), message(&v)));
            }
        }
        for r in mine.into_iter().filter(|r| matches(r)) {
            push(&mut out, r);
        }
        if !q.is_empty() && out.len() < limit {
            let cred = token.clone().unwrap_or(Cred::None);
            let url = match kind {
                "github" => format!(
                    "{}/search/repositories?q={}&per_page={}",
                    self.api(),
                    enc(q),
                    limit.min(50)
                ),
                "gitlab" => format!(
                    "{}/projects?search={}&order_by=last_activity_at&per_page={}",
                    self.api(),
                    enc(q),
                    limit.min(50)
                ),
                _ => format!("{}/repos/search?q={}&limit={}", self.api(), enc(q), limit.min(50)),
            };
            match self.ok(reqwest::Method::GET, &url, &cred, None).await {
                Ok(v) => {
                    let items = v
                        .get("items")
                        .or_else(|| v.get("data"))
                        .and_then(Value::as_array)
                        .or_else(|| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    for r in items.iter().filter_map(|r| self.found_repo(r)) {
                        push(&mut out, r);
                    }
                }
                Err(e) => found.notes.push(format!("search: {e}")),
            }
        }
        out.truncate(limit);
        found.repositories = out;
        Ok(found)
    }

    /// Every repository of the app's installations (at most 10 installations of 100 each).
    async fn installation_repos(&self) -> Result<Vec<Value>, String> {
        let Some(jwt) = self.app_jwt()? else {
            return Ok(Vec::new());
        };
        let list = self
            .ok(
                reqwest::Method::GET,
                &format!("{}/app/installations?per_page=10", self.api()),
                &jwt,
                None,
            )
            .await?;
        let mut out = Vec::new();
        for inst in list.as_array().into_iter().flatten() {
            let Some(id) = inst.get("id").and_then(Value::as_i64) else {
                continue;
            };
            let tok = self
                .ok(
                    reqwest::Method::POST,
                    &format!("{}/app/installations/{id}/access_tokens", self.api()),
                    &jwt,
                    Some(json!({ "permissions": { "metadata": "read" } })),
                )
                .await?;
            let Some(t) = tok.get("token").and_then(Value::as_str) else {
                continue;
            };
            let v = self
                .ok(
                    reqwest::Method::GET,
                    &format!("{}/installation/repositories?per_page=100", self.api()),
                    &Cred::Bearer(t.to_string()),
                    None,
                )
                .await?;
            for r in v.get("repositories").and_then(Value::as_array).into_iter().flatten() {
                if let Some(mut r) = self.found_repo(r) {
                    r["canPush"] = json!(true);
                    out.push(r);
                }
            }
        }
        Ok(out)
    }

    /// One repository from a host's answer, as the picker shows it.
    fn found_repo(&self, r: &Value) -> Option<Value> {
        let s = |p: &str| r.pointer(p).and_then(Value::as_str).map(str::to_string);
        let (owner, name, default, web, updated) = match self.host.kind() {
            "gitlab" => (
                s("/namespace/full_path")?,
                s("/path")?,
                s("/default_branch"),
                s("/web_url"),
                s("/last_activity_at"),
            ),
            _ => (
                s("/owner/login")?,
                s("/name")?,
                s("/default_branch"),
                s("/html_url"),
                s("/pushed_at").or_else(|| s("/updated_at")),
            ),
        };
        let mut v = json!({ "owner": owner, "name": name });
        if let Some(d) = s("/description").filter(|d| !d.is_empty()) {
            v["description"] = json!(d);
        }
        if let Some(d) = default {
            v["defaultBranch"] = json!(d);
        }
        if let Some(w) = web {
            v["webUrl"] = json!(w);
        }
        if let Some(u) = updated {
            v["updatedAt"] = json!(u);
        }
        let private = match self.host.kind() {
            "gitlab" => s("/visibility").map(|x| x != "public"),
            _ => r.get("private").and_then(Value::as_bool),
        };
        v["private"] = json!(private.unwrap_or(false));
        for (k, p) in [("fork", "/fork"), ("archived", "/archived")] {
            if r.pointer(p).and_then(Value::as_bool) == Some(true) {
                v[k] = json!(true);
            }
        }
        let push = match self.host.kind() {
            "gitlab" => {
                let level = |p: &str| r.pointer(p).and_then(Value::as_i64);
                match (
                    level("/permissions/project_access/access_level"),
                    level("/permissions/group_access/access_level"),
                ) {
                    (None, None) => None,
                    (a, b) => Some(a.unwrap_or(0).max(b.unwrap_or(0)) >= 30),
                }
            }
            _ => r.pointer("/permissions/push").and_then(Value::as_bool),
        };
        if let Some(p) = push {
            v["canPush"] = json!(p);
        }
        Some(v)
    }

    /// What `putCodeHost` reports: whether the credential works, and what it reaches.
    pub async fn check(&self) -> Value {
        let mut out = json!({ "ok": true });
        let mut notes: Vec<String> = Vec::new();
        if let Some(app) = &self.host.spec.auth.github_app {
            match self.app_jwt() {
                Err(e) => {
                    out["ok"] = json!(false);
                    notes.push(e);
                }
                Ok(Some(jwt)) => {
                    match self
                        .ok(
                            reqwest::Method::GET,
                            &format!("{}/app/installations?per_page=100", self.api()),
                            &jwt,
                            None,
                        )
                        .await
                    {
                        Ok(v) => {
                            let owners: Vec<Value> = v
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(|i| i.pointer("/account/login").cloned())
                                .collect();
                            out["installations"] = Value::Array(owners);
                            notes.push(format!("app {} authenticated", app.app_id));
                        }
                        Err(e) => {
                            out["ok"] = json!(false);
                            notes.push(e);
                        }
                    }
                }
                Ok(None) => {}
            }
        }
        for (what, t) in [
            ("token", &self.host.spec.auth.token),
            ("pullRequestUser", &self.host.spec.auth.pull_request_user),
        ] {
            let Some(t) = t else { continue };
            let cred = match self.token_cred(t) {
                Ok(c) => c,
                Err(e) => {
                    out["ok"] = json!(false);
                    notes.push(e);
                    continue;
                }
            };
            let url = match self.host.kind() {
                "github" | "gitea" => format!("{}/user", self.api()),
                "gitlab" => format!("{}/user", self.api()),
                "bitbucket" => format!("{}/user", self.api()),
                _ => continue,
            };
            match self.ok(reqwest::Method::GET, &url, &cred, None).await {
                Ok(v) => {
                    let who = v
                        .get("login")
                        .or_else(|| v.get("username"))
                        .or_else(|| v.get("display_name"))
                        .and_then(Value::as_str)
                        .unwrap_or("?");
                    out[if what == "token" {
                        "user"
                    } else {
                        "pullRequestUserLogin"
                    }] = json!(who);
                    notes.push(format!("{what} authenticates as {who}"));
                }
                Err(e) => {
                    // A project or repository token may not read /user; that is not a failure.
                    notes.push(format!("{what}: {e}"));
                }
            }
        }
        if !self.host.can_write() {
            notes.push("no credential: Forge can clone public repositories here, and cannot push".into());
        }
        out["notes"] = json!(notes);
        out
    }
}

/// What [`Api::find_repositories`] found.
#[derive(Debug, Default)]
pub struct Found {
    pub repositories: Vec<Value>,
    /// Why some results may be missing: a refused search, an installation that failed.
    pub notes: Vec<String>,
    /// `githubApp`, `token`, `localLogin` or `none`.
    pub credential: &'static str,
}

/// The repository a search names exactly on `host`: `owner/name`, `host/owner/name` or a URL.
pub fn exact(host: &str, q: &str) -> Option<RepoId> {
    let q = q.trim();
    if q.is_empty() || q.contains(char::is_whitespace) {
        return None;
    }
    let id = if q.contains("://") || q.starts_with("git@") {
        crate::hosts::parse_url(q).ok()?
    } else if q.split('/').next() == Some(host) {
        crate::hosts::parse_path(q).ok()?
    } else if q.contains('/') {
        crate::hosts::parse_path(&format!("{host}/{q}")).ok()?
    } else {
        return None;
    };
    (id.host == host).then_some(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_names() {
        let id = |o: &str, n: &str| RepoId {
            host: "github.com".into(),
            owner: o.into(),
            name: n.into(),
        };
        assert_eq!(exact("github.com", "acme/tools"), Some(id("acme", "tools")));
        assert_eq!(
            exact("github.com", " github.com/acme/tools.git "),
            Some(id("acme", "tools"))
        );
        assert_eq!(
            exact("github.com", "https://github.com/acme/tools"),
            Some(id("acme", "tools"))
        );
        assert_eq!(exact("github.com", "https://gitlab.com/acme/tools"), None);
        assert_eq!(exact("github.com", "tools"), None);
        assert_eq!(exact("github.com", "acme tools"), None);
        assert_eq!(exact("github.com", ""), None);
    }

    #[test]
    fn picker_rows() {
        let gh = crate::hosts::builtin()
            .into_iter()
            .find(|h| h.host == "github.com")
            .unwrap();
        let none = |_: &str| None;
        let api = Api {
            http: &client(),
            host: &gh,
            secrets: &none,
        };
        let r = api
            .found_repo(&json!({
                "name": "tools", "owner": { "login": "acme" }, "private": true, "fork": false,
                "default_branch": "trunk", "html_url": "https://github.com/acme/tools",
                "description": "", "permissions": { "push": false }, "pushed_at": "2026-12-01T00:00:00Z"
            }))
            .unwrap();
        assert_eq!(
            r,
            json!({ "owner": "acme", "name": "tools", "defaultBranch": "trunk", "private": true,
                    "webUrl": "https://github.com/acme/tools", "updatedAt": "2026-12-01T00:00:00Z", "canPush": false })
        );
        let gl = crate::hosts::builtin()
            .into_iter()
            .find(|h| h.host == "gitlab.com")
            .unwrap();
        let api = Api {
            http: &client(),
            host: &gl,
            secrets: &none,
        };
        let r = api
            .found_repo(&json!({
                "path": "p", "namespace": { "full_path": "g/sub" }, "visibility": "public",
                "permissions": { "project_access": null, "group_access": { "access_level": 40 } }
            }))
            .unwrap();
        assert_eq!(r["owner"], "g/sub");
        assert_eq!(r["private"], false);
        assert_eq!(r["canPush"], true);
    }

    #[test]
    fn encodes() {
        assert_eq!(enc("group/sub/p"), "group%2Fsub%2Fp");
        assert_eq!(enc_path("forge/run_1"), "forge/run_1");
    }
}
