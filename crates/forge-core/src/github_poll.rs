//! Poll GitHub issues and repository activity through the existing provider dispatch.

mod issues;

use crate::db::{FACTORY_COLS, FactoryRow};
use crate::{api_intake, api_runs, codehost, db, hosts, intake, runs::EngineError, server, server::AppState, validate};
use anyhow::{Context, Result, bail, ensure};
use reqwest::{StatusCode, Url, header};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

const HOST: &str = "github.com";
const INTERVAL: Duration = Duration::from_secs(60);
const RETENTION_MS: i64 = 30 * 24 * 60 * 60 * 1000;
const LATENCY_MS: i64 = 6 * 60 * 60 * 1000;
const PAGE_SIZE: usize = 100;
const FEED_LIMIT: usize = 300;

pub(crate) fn start(state: &Arc<AppState>) {
    let state = Arc::downgrade(state);
    let mut poller = Poller {
        http: codehost::client_builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("the GitHub polling client builds"),
        api: Url::parse("https://api.github.com").expect("GitHub API URL"),
        interval: INTERVAL,
        backoff: Duration::ZERO,
    };
    tokio::spawn(async move {
        loop {
            let Some(state) = state.upgrade() else { break };
            if let Err(error) = poller.sweep(&state).await {
                tracing::warn!("GitHub poll: {error:#}");
            }
            drop(state);
            tokio::time::sleep(poller.interval.max(poller.backoff)).await;
        }
    });
}

struct Poller {
    http: reqwest::Client,
    api: Url,
    interval: Duration,
    backoff: Duration,
}

#[derive(Deserialize)]
struct Repository {
    id: u64,
    full_name: String,
    default_branch: String,
}

#[derive(Deserialize)]
struct Activity {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    repo: EventRepository,
    actor: Value,
    created_at: chrono::DateTime<chrono::Utc>,
    payload: Value,
}

#[derive(Deserialize)]
struct EventRepository {
    id: u64,
}

struct PolledEvent {
    name: String,
    delivery_id: String,
    payload: Value,
}

struct Feed {
    repo: Repository,
    activity: Vec<Activity>,
    oldest: Option<i64>,
    saturated: bool,
}

fn github_repositories(checked: &validate::Checked) -> BTreeSet<String> {
    checked.tree.factory_value().map_or_else(BTreeSet::new, |factory| {
        hosts::listed_repositories(factory)
            .into_iter()
            .filter(|(forge, _, _, _)| hosts::host_for_forge(forge) == HOST)
            .filter_map(|(_, owner, repo, _)| {
                // These are separate URL path components, even when a spec is invalid.
                let valid = |s: &str| {
                    !matches!(s, "" | "." | "..") && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                };
                (valid(&owner) && valid(&repo)).then(|| format!("{owner}/{repo}").to_ascii_lowercase())
            })
            .collect()
    })
}

struct Subscription {
    factory: FactoryRow,
    issue_generation: i64,
}

type Subscriptions = BTreeMap<String, Vec<Subscription>>;

pub(crate) async fn reset_issue_cache(state: Arc<AppState>, req: axum::extract::Request) -> axum::response::Response {
    let ctx = server::factory_ctx(&req);
    let repo = format!("{}/{}", api_runs::segment(&req, 4), api_runs::segment(&req, 5)).to_ascii_lowercase();
    let checked = match server::checked(ctx.root.clone()).await {
        Ok(checked) => checked,
        Err(response) => return response,
    };
    if !github_repositories(&checked).contains(&repo) {
        return server::problem(
            StatusCode::NOT_FOUND,
            "GitHub repository is not listed in this factory",
            json!({}),
        );
    }
    match api_runs::tx(&state, move |tx, env| {
        let root = ctx.root.to_string_lossy();
        let still_registered = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM factories WHERE id = ?1 AND source = ?2 AND removed_at IS NULL)",
            params![ctx.id, root],
            |row| row.get::<_, bool>(0),
        )?;
        if !still_registered {
            return Err(EngineError::NotFound("factory source changed".into()));
        }
        let cleared = issues::reset(tx, &ctx.id, &root, &repo, env.now)?;
        Ok(json!({"repository": repo, "cleared": cleared}))
    })
    .await
    {
        Ok(result) => api_runs::json_ok(result),
        Err(response) => response,
    }
}

/// Establish the activation boundary before any requests, including if the token or API is down.
fn subscriptions(state: &AppState, now: i64) -> Result<Subscriptions> {
    let factories = state.db().factories()?;
    let mut subscriptions = Subscriptions::new();
    for factory in factories {
        let checked = validate::check(Path::new(&factory.source));
        for repo in github_repositories(&checked) {
            subscriptions.entry(repo).or_default().push(Subscription {
                factory: factory.clone(),
                issue_generation: 0,
            });
        }
    }
    let mut db = state.db();
    let tx = db.conn().transaction()?;
    for (repo, factories) in &mut subscriptions {
        for subscription in factories {
            let factory = &subscription.factory;
            tx.execute(
                "INSERT OR IGNORE INTO github_poll_state (factory_id, factory_root, repository, enabled_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![factory.id, factory.source, repo, now],
            )?;
            subscription.issue_generation = tx.query_row(
                "SELECT issue_generation FROM github_poll_state
                 WHERE factory_id = ?1 AND factory_root = ?2 AND repository = ?3",
                params![factory.id, factory.source, repo],
                |row| row.get(0),
            )?;
        }
    }
    tx.commit()?;
    Ok(subscriptions)
}

fn credential(state: &AppState) -> Result<String> {
    if let Some(token) = state.secret("FORGE_GITHUB_POLL_TOKEN") {
        return Ok(token);
    }
    let host = hosts::find(state.db().conn_ref(), HOST)?;
    if let Some(auth) = host
        .filter(|host| host.kind() == "github")
        .and_then(|host| host.spec.auth.token)
    {
        return state
            .secret(&auth.secret_name)
            .with_context(|| format!("GitHub code host token secret {} is unset", auth.secret_name));
    }
    state
        .secret("GH_TOKEN")
        .or_else(|| state.secret("GITHUB_TOKEN"))
        .context("set FORGE_GITHUB_POLL_TOKEN or configure a GitHub token")
}

impl Poller {
    async fn sweep(&mut self, state: &Arc<AppState>) -> Result<()> {
        self.interval = INTERVAL;
        self.backoff = Duration::ZERO;
        let now = state.now();
        let (subscriptions, token) = {
            let state = state.clone();
            tokio::task::spawn_blocking(move || {
                let subscriptions = subscriptions(&state, now)?;
                let token = if subscriptions.is_empty() {
                    String::new()
                } else {
                    credential(&state)?
                };
                Ok::<_, anyhow::Error>((subscriptions, token))
            })
            .await??
        };
        for (repo, factories) in subscriptions {
            match self.fetch(&repo, &token).await {
                Ok(feed) => {
                    let issue_scan = self.fetch_issues(&repo, &token).await;
                    if let Err(error) = &issue_scan {
                        tracing::warn!(%repo, "GitHub issue poll: {error:#}");
                    }
                    let state = state.clone();
                    tokio::task::spawn_blocking(move || {
                        for subscription in &factories {
                            if let Err(error) =
                                apply(&state, subscription, &repo, now, &feed, issue_scan.as_deref().ok())
                            {
                                tracing::warn!(factory = %subscription.factory.id, %repo, "GitHub poll: {error:#}");
                            }
                        }
                    })
                    .await?;
                }
                Err(error) if !self.backoff.is_zero() => return Err(error.context(repo)),
                Err(error) => tracing::warn!(%repo, "GitHub poll: {error:#}"),
            }
            if !self.backoff.is_zero() {
                break;
            }
        }
        Ok(())
    }

    async fn get(&mut self, url: Url, token: &str) -> Result<reqwest::Response> {
        let response = self
            .http
            .get(url)
            .header(header::ACCEPT, "application/vnd.github+json")
            .header("x-github-api-version", "2022-11-28")
            .bearer_auth(token)
            .send()
            .await?;
        let headers = response.headers();
        let seconds = |key| headers.get(key)?.to_str().ok()?.parse().ok().map(Duration::from_secs);
        let status = response.status();
        self.interval = self.interval.max(seconds("x-poll-interval").unwrap_or_default());
        if headers.get("x-ratelimit-remaining").is_some_and(|v| v == "0") {
            let now = Duration::from_secs(chrono::Utc::now().timestamp().max(0) as u64);
            self.backoff = seconds("x-ratelimit-reset")
                .unwrap_or(now)
                .saturating_sub(now)
                .max(INTERVAL);
        }
        if let Some(delay) = seconds("retry-after") {
            self.backoff = self.backoff.max(delay).max(INTERVAL);
        }
        if status != StatusCode::OK {
            let limited = status == StatusCode::TOO_MANY_REQUESTS
                || (status == StatusCode::FORBIDDEN
                    && self.backoff.is_zero()
                    && response.json::<Value>().await.is_ok_and(|body| {
                        body["message"]
                            .as_str()
                            .is_some_and(|m| m.to_ascii_lowercase().contains("rate limit"))
                    }));
            if limited {
                self.backoff = self.backoff.max(INTERVAL);
            }
            bail!("GitHub returned HTTP {status}");
        }
        Ok(response)
    }

    async fn fetch(&mut self, name: &str, token: &str) -> Result<Feed> {
        let url = self.api.join(&format!("/repos/{name}"))?;
        let repo: Repository = self.get(url.clone(), token).await?.json().await?;
        ensure!(
            repo.full_name.eq_ignore_ascii_case(name),
            "GitHub returned a different repository"
        );
        let events_url = Url::parse(&format!("{url}/events"))?;
        let mut activity = Vec::new();
        for page in 1..=FEED_LIMIT / PAGE_SIZE {
            ensure!(
                self.backoff.is_zero(),
                "GitHub rate limit reached before the scan finished"
            );
            let mut url = events_url.clone();
            url.query_pairs_mut()
                .append_pair("per_page", &PAGE_SIZE.to_string())
                .append_pair("page", &page.to_string());
            let response = self.get(url, token).await?;
            // Use only the relation, and construct each URL on the same authenticated endpoint.
            let has_next = has_next_page(&response);
            let batch: Vec<Activity> = response.json().await?;
            activity.extend(batch);
            if !has_next {
                break;
            }
        }
        let saturated = activity.len() >= FEED_LIMIT;
        let oldest = activity.iter().map(|event| event.created_at.timestamp_millis()).min();
        ensure!(
            activity.iter().all(|event| event.repo.id == repo.id),
            "GitHub returned an event from a different repository"
        );
        activity.sort_by_key(|event| event.created_at);
        Ok(Feed {
            repo,
            activity,
            oldest,
            saturated,
        })
    }

    async fn fetch_issues(&mut self, name: &str, token: &str) -> Result<Vec<issues::Issue>> {
        let base = self.api.join(&format!("/repos/{name}/issues"))?;
        let mut items = Vec::new();
        for page in 1_u64.. {
            ensure!(
                self.backoff.is_zero(),
                "GitHub rate limit reached before the issue scan finished"
            );
            let mut url = base.clone();
            url.query_pairs_mut()
                .append_pair("state", "all")
                .append_pair("sort", "created")
                .append_pair("direction", "asc")
                .append_pair("per_page", &PAGE_SIZE.to_string())
                .append_pair("page", &page.to_string());
            let response = self.get(url, token).await?;
            let has_next = has_next_page(&response);
            items.extend(response.json::<Vec<Value>>().await?);
            if !has_next {
                return issues::Issue::list(items);
            }
        }
        unreachable!()
    }
}

fn has_next_page(response: &reqwest::Response) -> bool {
    response
        .headers()
        .get_all(header::LINK)
        .iter()
        .any(|link| link.to_str().is_ok_and(|value| value.contains("rel=\"next\"")))
}

fn normalize(repo: &Repository, event: &Activity) -> Result<Option<PolledEvent>> {
    let action = event.payload["action"].as_str();
    let header = match (event.kind.as_str(), action) {
        ("PullRequestEvent", Some("opened" | "closed" | "merged")) => "pull_request",
        ("PushEvent", _) => "push",
        _ => return Ok(None),
    };
    let mut payload = event.payload.clone();
    let (name, _) = intake::github_event(header, &payload);
    let repo_url = format!("https://{HOST}/{}", repo.full_name);
    let mut delivery_id = format!("github-poll:{}:{}", repo.id, event.id);
    match header {
        "push" => {
            let reference = payload["ref"].as_str().context("GitHub push has no ref")?;
            if reference.strip_prefix("refs/heads/") != Some(repo.default_branch.as_str()) {
                return Ok(None);
            }
            let sha = |key| {
                payload[key]
                    .as_str()
                    .filter(|s| s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit()))
                    .with_context(|| format!("GitHub push has no valid {key} SHA"))
            };
            let before = sha("before")?;
            let head = sha("head")?;
            if head == before || head.bytes().all(|b| b == b'0') {
                return Ok(None);
            }
            payload = json!({
                "ref": reference, "before": before, "after": head,
                "compare": format!("{repo_url}/compare/{before}...{head}"),
            });
        }
        "pull_request" => {
            let number = payload["pull_request"]["number"]
                .as_u64()
                .or_else(|| payload["number"].as_u64());
            let number = number.context("GitHub pull request event has no number")?;
            ensure!(
                payload["pull_request"].is_object(),
                "GitHub pull request event has no pull request"
            );
            payload["pull_request"]["number"] = json!(number);
            if name == "pull_request_merged" {
                // The API can represent a merge either as a closed PR with merged=true or as merged.
                delivery_id = format!("github-poll:{}:merged:{number}", repo.id);
            }
        }
        _ => unreachable!("only supported GitHub events are normalized"),
    }
    payload["repository"] = json!({ "full_name": repo.full_name, "html_url": repo_url });
    payload["sender"] = event.actor.clone();
    Ok(Some(PolledEvent {
        name,
        delivery_id,
        payload,
    }))
}

fn apply(
    state: &AppState,
    subscription: &Subscription,
    repo: &str,
    now: i64,
    feed: &Feed,
    issue_scan: Option<&[issues::Issue]>,
) -> Result<()> {
    let factory = &subscription.factory;
    let checked = validate::check(Path::new(&factory.source));
    if !github_repositories(&checked).contains(repo) {
        return Ok(());
    }
    let mut db = state.db();
    let tx = db.conn().transaction()?;
    let current = tx
        .query_row(
            &format!("SELECT {FACTORY_COLS} FROM factories WHERE id = ?1 AND source = ?2 AND removed_at IS NULL"),
            params![factory.id, factory.source],
            db::factory_row,
        )
        .optional()?;
    let Some(factory) = current else { return Ok(()) };
    let key = params![factory.id, factory.source, repo];
    let (enabled_at, scanned_at): (i64, Option<i64>) = tx.query_row(
        "SELECT enabled_at, scanned_at FROM github_poll_state WHERE factory_id = ?1 AND factory_root = ?2 AND repository = ?3",
        key,
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let earliest_unseen = scanned_at.map_or(enabled_at, |at| enabled_at.max(at - LATENCY_MS));
    if now - earliest_unseen >= RETENTION_MS || (feed.saturated && feed.oldest.is_some_and(|at| at > earliest_unseen)) {
        tracing::warn!(factory = %factory.id, %repo, "GitHub event feed may have lost events outside its retention window");
    }
    let env = state.env();
    if let Some(issue_scan) = issue_scan {
        issues::apply(&tx, subscription, repo, &feed.repo, issue_scan, |event| {
            api_intake::dispatch_polled_github(
                &tx,
                &env,
                &factory,
                &checked,
                &event.name,
                event.delivery_id,
                event.payload,
            )?;
            Ok(())
        })?;
    }
    for activity in feed
        .activity
        .iter()
        .filter(|event| event.created_at.timestamp_millis() > enabled_at)
    {
        if let Some(event) = normalize(&feed.repo, activity)? {
            api_intake::dispatch_polled_github(
                &tx,
                &env,
                &factory,
                &checked,
                &event.name,
                event.delivery_id,
                event.payload,
            )?;
        }
    }
    tx.execute(
        "UPDATE github_poll_state SET scanned_at = ?4 WHERE factory_id = ?1 AND factory_root = ?2 AND repository = ?3",
        params![factory.id, factory.source, repo, now],
    )?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests;
