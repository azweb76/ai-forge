//! The scheduler inside `forge serve` (phase 5).
//!
//! Every [`INTERVAL`] it walks the enabled factories, finds each enabled automation's
//! `schedule`/`cron_fired` triggers, and fires those due in the current UTC minute by calling
//! `createRun` through the server's own router with the service credential. A five-field
//! schedule fires at most once per minute. `@every` is measured from when the server starts.
//! Ticks missed while the server was down, or while the scheduler was held up, are not replayed.

use crate::cron::{self, Schedule};
use crate::server::{AppState, app};
use crate::validate;
use axum::body::Body;
use axum::http::{Request, header};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tower::ServiceExt;

/// How often the scheduler looks. Shorter than a minute, so every minute is seen.
pub const INTERVAL: Duration = Duration::from_secs(15);

/// What the scheduler remembers between ticks.
#[derive(Debug, Default)]
pub struct Timers {
    /// The last UTC minute whose five-field schedules were fired.
    pub(crate) last_minute: Option<i64>,
    /// When each `@every` schedule fires next, in Unix milliseconds, by
    /// `factory/automation/schedule`.
    pub(crate) every_next: HashMap<String, i64>,
}

/// One schedule that fired.
#[derive(Debug, Clone)]
pub struct Fired {
    pub factory: String,
    pub automation: String,
    pub schedule: String,
    /// `createRun`'s status code.
    pub status: u16,
    pub run: Option<String>,
    pub detail: Option<String>,
}

/// A schedule trigger's label: its `name`, or its cron expression when it has none. `createRun`
/// takes the label in `schedule`.
pub fn label(trigger: &Value) -> Option<String> {
    let sched = trigger.get("schedule")?;
    sched
        .get("name")
        .and_then(Value::as_str)
        .filter(|n| !n.trim().is_empty())
        .or_else(|| sched.get("cron").and_then(Value::as_str))
        .map(|s| s.trim().to_string())
}

/// Whether `trigger` is a schedule trigger.
pub fn is_schedule(trigger: &Value) -> bool {
    trigger.get("provider").and_then(Value::as_str) == Some("schedule")
        && trigger.get("event").and_then(Value::as_str) == Some("cron_fired")
}

struct Due {
    factory: String,
    automation: String,
    schedule: String,
}

/// Fires every schedule that is due now. Returns what fired, for tests and the log.
pub async fn tick(state: &Arc<AppState>) -> Vec<Fired> {
    let now = state.now();
    let minute = now.div_euclid(60_000);
    let factories = match state.db().factories() {
        Ok(f) => f,
        Err(e) => {
            tracing::error!("scheduler: list factories: {e}");
            return Vec::new();
        }
    };
    let new_minute = {
        let t = state.scheduler.lock().unwrap_or_else(|e| e.into_inner());
        t.last_minute != Some(minute)
    };
    let mut due = Vec::new();
    let mut seen_every = Vec::new();
    for f in factories.into_iter().filter(|f| f.enabled) {
        let root = std::path::PathBuf::from(&f.source);
        let Ok(checked) = tokio::task::spawn_blocking(move || validate::check(&root)).await else {
            continue;
        };
        for a in &checked.tree.automations {
            let Some(md) = &a.data else { continue };
            let front = &md.front.value;
            if front.get("enabled").and_then(Value::as_bool) == Some(false) {
                continue;
            }
            for tr in front.get("triggers").and_then(Value::as_array).into_iter().flatten() {
                if !is_schedule(tr) {
                    continue;
                }
                let (Some(name), Some(expr)) = (label(tr), tr.pointer("/schedule/cron").and_then(Value::as_str)) else {
                    continue;
                };
                let Ok(schedule) = cron::parse(expr) else { continue };
                let fire = match &schedule {
                    Schedule::Every(d) => {
                        let key = format!("{}/{}/{name}", f.id, a.id);
                        seen_every.push(key.clone());
                        let mut t = state.scheduler.lock().unwrap_or_else(|e| e.into_inner());
                        let step = d.as_millis().max(60_000) as i64;
                        let next = *t.every_next.entry(key.clone()).or_insert(now + step);
                        if now >= next {
                            t.every_next.insert(key, now + step);
                            true
                        } else {
                            false
                        }
                    }
                    fields => new_minute && fields.fires_at(minute),
                };
                if fire {
                    due.push(Due {
                        factory: f.id.clone(),
                        automation: a.id.clone(),
                        schedule: name,
                    });
                }
            }
        }
    }
    {
        let mut t = state.scheduler.lock().unwrap_or_else(|e| e.into_inner());
        t.last_minute = Some(minute);
        // A schedule that is gone starts over if it comes back.
        t.every_next.retain(|k, _| seen_every.contains(k));
    }
    let mut fired = Vec::new();
    for d in due {
        let f = fire(state, &d, now).await;
        match f.status {
            201 => tracing::info!(
                "scheduler: {}/{} schedule `{}` started {}",
                f.factory,
                f.automation,
                f.schedule,
                f.run.as_deref().unwrap_or("")
            ),
            s => tracing::warn!(
                "scheduler: {}/{} schedule `{}`: createRun answered {s}: {}",
                f.factory,
                f.automation,
                f.schedule,
                f.detail.as_deref().unwrap_or("")
            ),
        }
        fired.push(f);
    }
    fired
}

/// Calls `createRun` through the router, as any client would, with the service credential.
async fn fire(state: &Arc<AppState>, d: &Due, now: i64) -> Fired {
    let origin = state.config.origin();
    let body = json!({
        "intent": format!(
            "Scheduled run of automation `{}` (schedule `{}`) at {}.",
            d.automation,
            d.schedule,
            crate::runs::time(now)
        ),
        "automation": d.automation,
        "schedule": d.schedule,
    });
    let req = Request::builder()
        .method("POST")
        .uri(format!("/factories/{}/runs", d.factory))
        .header(header::HOST, format!("{}:{}", origin.host, origin.port))
        .header(header::AUTHORIZATION, format!("Bearer {}", state.service_token()))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .expect("request builds");
    let mut out = Fired {
        factory: d.factory.clone(),
        automation: d.automation.clone(),
        schedule: d.schedule.clone(),
        status: 0,
        run: None,
        detail: None,
    };
    let resp = match app(state.clone()).oneshot(req).await {
        Ok(r) => r,
        Err(e) => match e {},
    };
    out.status = resp.status().as_u16();
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
        .await
        .unwrap_or_default();
    let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if out.status == 201 {
        out.run = v.get("id").and_then(Value::as_str).map(str::to_string);
    } else {
        out.detail = v.get("detail").and_then(Value::as_str).map(str::to_string);
    }
    out
}
