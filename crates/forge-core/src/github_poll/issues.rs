//! Compare complete issue scans and record changes in the delivery transaction.

use super::{PolledEvent, Repository, Subscription};
use crate::intake::hex;
use anyhow::{Result, ensure};
use chrono::{DateTime, Utc};
use rusqlite::{OptionalExtension, Transaction, params};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[derive(Deserialize)]
pub(super) struct Issue {
    number: i64,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    state: String,
    #[serde(flatten)]
    fields: serde_json::Map<String, Value>,
}

impl Issue {
    pub(super) fn list(items: Vec<Value>) -> Result<Vec<Self>> {
        let mut issues: Vec<Self> = items
            .into_iter()
            .filter(|item| item.get("pull_request").is_none())
            .map(serde_json::from_value)
            .collect::<serde_json::Result<_>>()?;
        ensure!(
            issues
                .iter()
                .all(|i| i.number > 0 && matches!(i.state.as_str(), "open" | "closed")),
            "GitHub returned an invalid issue number or state"
        );
        // Page contents can overlap if the upstream list changes mid-scan.
        issues.sort_by_key(|i| (i.number, std::cmp::Reverse(i.updated_at)));
        issues.dedup_by_key(|i| i.number);
        issues.sort_by_key(|i| (i.created_at, i.number));
        Ok(issues)
    }

    fn fingerprint(&self) -> String {
        let names = |field: &str, key: &str| {
            let mut values: Vec<_> = self
                .fields
                .get(field)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|value| value[key].as_str())
                .collect();
            values.sort_unstable();
            values.dedup();
            values
        };
        let field = |name| self.fields.get(name).unwrap_or(&Value::Null);
        let snapshot = json!([
            field("title"),
            field("body"),
            field("state_reason"),
            field("locked"),
            field("milestone")["number"],
            names("labels", "name"),
            names("assignees", "login"),
        ]);
        hex(&Sha256::digest(snapshot.to_string()))
    }

    fn payload(&self, repo: &Repository, action: &str) -> Value {
        let mut issue = json!({
            "number": self.number,
            "state": self.state,
            "created_at": self.created_at,
            "updated_at": self.updated_at,
        });
        for key in [
            "title",
            "body",
            "state_reason",
            "locked",
            "milestone",
            "labels",
            "assignees",
            "user",
        ] {
            if let Some(value) = self.fields.get(key) {
                issue[key] = value.clone();
            }
        }
        let repo_url = format!("https://github.com/{}", repo.full_name);
        issue["html_url"] = json!(format!("{repo_url}/issues/{}", self.number));
        json!({
            "action": action,
            "issue": issue,
            "repository": { "full_name": repo.full_name, "html_url": repo_url },
        })
    }
}

pub(super) fn apply(
    tx: &Transaction,
    subscription: &Subscription,
    name: &str,
    repo: &Repository,
    issues: &[Issue],
    mut deliver: impl FnMut(PolledEvent) -> Result<()>,
) -> Result<()> {
    let factory = &subscription.factory.id;
    let root = &subscription.factory.source;
    let generation: i64 = tx.query_row(
        "SELECT issue_generation FROM github_poll_state
         WHERE factory_id = ?1 AND factory_root = ?2 AND repository = ?3",
        params![factory, root, name],
        |r| r.get(0),
    )?;
    if generation != subscription.issue_generation {
        return Ok(());
    }
    let root_id = hex(&Sha256::digest(root));
    for issue in issues {
        let fingerprint = issue.fingerprint();
        let previous: Option<(String, String, i64)> = tx
            .query_row(
                "SELECT state, fingerprint, revision FROM github_issue_state
             WHERE factory_id = ?1 AND factory_root = ?2 AND repository = ?3 AND number = ?4",
                params![factory, root, name, issue.number],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let (event, revision) = match previous {
            None => ((issue.state == "open").then_some(("opened", "issue_created")), 1),
            Some((state, old, _)) if state == issue.state && old == fingerprint => continue,
            Some((state, _, revision)) => {
                let event = match (state.as_str(), issue.state.as_str()) {
                    ("open", "closed") => ("closed", "issue_closed"),
                    ("closed", "open") => ("reopened", "issue_reopened"),
                    _ => ("edited", "issue_updated"),
                };
                (Some(event), revision + 1)
            }
        };
        if let Some((action, name)) = event {
            deliver(PolledEvent {
                name: name.into(),
                delivery_id: format!(
                    "github-issue:{}:{root_id}:{generation}:{}:{revision}",
                    repo.id, issue.number
                ),
                payload: issue.payload(repo, action),
            })?;
        }
        tx.execute(
            "INSERT INTO github_issue_state
                 (factory_id, factory_root, repository, number, state, fingerprint, revision)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(factory_id, factory_root, repository, number) DO UPDATE SET
                 state = excluded.state, fingerprint = excluded.fingerprint, revision = excluded.revision",
            params![factory, root, name, issue.number, issue.state, fingerprint, revision],
        )?;
    }
    Ok(())
}

pub(super) fn reset(tx: &Transaction, factory: &str, root: &str, repo: &str, now: i64) -> rusqlite::Result<usize> {
    tx.execute(
        "INSERT INTO github_poll_state (factory_id, factory_root, repository, enabled_at, issue_generation)
         VALUES (?1, ?2, ?3, ?4, 1)
         ON CONFLICT(factory_id, factory_root, repository) DO UPDATE
         SET issue_generation = issue_generation + 1",
        params![factory, root, repo, now],
    )?;
    tx.execute(
        "DELETE FROM github_issue_state WHERE factory_id = ?1 AND factory_root = ?2 AND repository = ?3",
        params![factory, root, repo],
    )
}
