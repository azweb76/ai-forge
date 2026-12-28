//! `forge.sqlite`: the runtime record. Only `forge serve` opens it.
//!
//! The connection takes SQLite's exclusive lock at startup and keeps it, so a second
//! `forge serve` on the same file is refused instead of interleaving writes.

use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use std::path::Path;

/// Each migration runs once, in order, inside one transaction.
const MIGRATIONS: &[(i64, &str)] = &[
    (
        1,
        "CREATE TABLE operator_tokens (
             id          INTEGER PRIMARY KEY,
             token_hash  TEXT NOT NULL UNIQUE,
             env_name    TEXT NOT NULL,
             created_at  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
             revoked_at  TEXT
         );",
    ),
    // Phase 2. Times are Unix milliseconds.
    (
        2,
        "CREATE TABLE factory_snapshots (
             id            INTEGER PRIMARY KEY,
             content_hash  TEXT NOT NULL UNIQUE,
             root          TEXT NOT NULL,
             git_commit    TEXT,
             tree          TEXT NOT NULL,
             created_at    INTEGER NOT NULL
         );
         CREATE TABLE runs (
             id                      TEXT PRIMARY KEY,
             snapshot_id             INTEGER NOT NULL REFERENCES factory_snapshots(id),
             factory_root            TEXT NOT NULL,
             intent                  TEXT NOT NULL,
             status                  TEXT NOT NULL
                 CHECK (status IN ('running', 'gated', 'done', 'failed', 'cancelled')),
             reason                  TEXT,
             repositories            TEXT NOT NULL,
             stage_visits            INTEGER NOT NULL DEFAULT 0,
             max_stage_visits        INTEGER NOT NULL,
             max_attempts_per_visit  INTEGER NOT NULL,
             max_wall_clock_minutes  INTEGER NOT NULL,
             pull_request            TEXT,
             created_at              INTEGER NOT NULL,
             updated_at              INTEGER NOT NULL,
             finished_at             INTEGER
         );
         CREATE INDEX runs_by_factory ON runs (factory_root, created_at);
         CREATE TABLE stage_visits (
             id           INTEGER PRIMARY KEY,
             run_id       TEXT NOT NULL REFERENCES runs(id),
             seq          INTEGER NOT NULL,
             scope        INTEGER NOT NULL,
             scope_name   TEXT NOT NULL,
             stage        TEXT NOT NULL,
             worker       TEXT NOT NULL,
             runner       TEXT,
             mode         TEXT NOT NULL CHECK (mode IN ('inline', 'child', 'scope', 'start')),
             status       TEXT NOT NULL
                 CHECK (status IN ('active', 'gated', 'routing', 'done', 'failed', 'cancelled')),
             outputs      TEXT,
             artifacts    TEXT NOT NULL DEFAULT '[]',
             next         TEXT,
             routings     INTEGER NOT NULL DEFAULT 0,
             attempts     INTEGER NOT NULL DEFAULT 0,
             created_at   INTEGER NOT NULL,
             finished_at  INTEGER,
             UNIQUE (run_id, seq)
         );
         CREATE TABLE gates (
             id           INTEGER PRIMARY KEY,
             visit_id     INTEGER NOT NULL REFERENCES stage_visits(id),
             name         TEXT NOT NULL,
             position     INTEGER NOT NULL,
             prompt       TEXT NOT NULL,
             outputs      TEXT NOT NULL,
             answer       TEXT,
             answered_by  TEXT,
             answered_at  INTEGER,
             opened_at    INTEGER NOT NULL,
             UNIQUE (visit_id, name)
         );
         CREATE TABLE sessions (
             id                TEXT PRIMARY KEY,
             run_id            TEXT NOT NULL REFERENCES runs(id),
             visit_id          INTEGER NOT NULL REFERENCES stage_visits(id),
             kind              TEXT NOT NULL CHECK (kind IN ('stage', 'routing', 'scorer')),
             runner            TEXT,
             status            TEXT NOT NULL
                 CHECK (status IN ('ready', 'preparing', 'running', 'finished', 'failed', 'cancelled')),
             attempt           INTEGER NOT NULL DEFAULT 0,
             packet            TEXT NOT NULL,
             secrets           TEXT NOT NULL DEFAULT '[]',
             lease_id          TEXT UNIQUE,
             lease_expires_at  INTEGER,
             machine_id        TEXT,
             exit_code         INTEGER,
             result            TEXT,
             error             TEXT,
             created_at        INTEGER NOT NULL,
             claimed_at        INTEGER,
             finished_at       INTEGER
         );
         CREATE INDEX sessions_ready ON sessions (status, created_at);
         CREATE TABLE session_logs (
             session_id  TEXT NOT NULL REFERENCES sessions(id),
             seq         INTEGER NOT NULL,
             attempt     INTEGER NOT NULL,
             runner_seq  INTEGER NOT NULL,
             chunk       TEXT NOT NULL,
             created_at  INTEGER NOT NULL,
             PRIMARY KEY (session_id, seq),
             UNIQUE (session_id, attempt, runner_seq)
         );
         CREATE TABLE runner_endpoints (
             name          TEXT PRIMARY KEY,
             provider      TEXT NOT NULL,
             capabilities  TEXT NOT NULL DEFAULT '{}',
             token_hash    TEXT,
             env_name      TEXT NOT NULL,
             created_at    INTEGER NOT NULL,
             revoked_at    INTEGER
         );
         CREATE TABLE runner_machines (
             id             TEXT PRIMARY KEY,
             machine        TEXT NOT NULL,
             provider       TEXT NOT NULL,
             names          TEXT NOT NULL,
             capabilities   TEXT NOT NULL DEFAULT '{}',
             token_hash     TEXT NOT NULL,
             registered_at  INTEGER NOT NULL,
             last_seen_at   INTEGER NOT NULL,
             last_session   TEXT,
             UNIQUE (machine, provider)
         );
         CREATE TABLE executors (
             harness     TEXT PRIMARY KEY,
             argv        TEXT NOT NULL,
             updated_by  TEXT NOT NULL,
             updated_at  INTEGER NOT NULL
         );",
    ),
    // Phase 3: placement. `runner_spec` is the session's runner file from the run's snapshot,
    // `placement` is what the runner reports (the image digest), and `started_at` is when the
    // runner moved the session from preparing to running.
    (
        3,
        "ALTER TABLE sessions ADD COLUMN runner_spec TEXT;
         ALTER TABLE sessions ADD COLUMN placement TEXT;
         ALTER TABLE sessions ADD COLUMN started_at INTEGER;",
    ),
];

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("another forge serve is using {0}; stop it or set FORGE_DB to a different file")]
    Locked(String),
    #[error("{0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("{0}")]
    Migration(String),
}

/// Phase 4b: factories. Every factory-scoped row moves under a factory. The rows themselves move
/// in [`migrate_4`]; this is the schema part.
const MIGRATION_4: &str = "
    CREATE TABLE factories (
        id            TEXT PRIMARY KEY,
        display_name  TEXT NOT NULL,
        source_kind   TEXT NOT NULL DEFAULT 'dir' CHECK (source_kind IN ('dir')),
        source        TEXT NOT NULL,
        enabled       INTEGER NOT NULL DEFAULT 1,
        created_at    INTEGER NOT NULL,
        updated_at    INTEGER NOT NULL,
        removed_at    INTEGER
    );
    ALTER TABLE operator_tokens ADD COLUMN factories TEXT;
    ALTER TABLE runs ADD COLUMN factory_id TEXT REFERENCES factories(id);
    DROP INDEX runs_by_factory;
    CREATE INDEX runs_by_factory ON runs (factory_id, created_at);
    ALTER TABLE sessions ADD COLUMN factory_id TEXT REFERENCES factories(id);
    CREATE INDEX sessions_ready_by_factory ON sessions (status, factory_id, created_at);
    CREATE TABLE factory_snapshots_4 (
        id            INTEGER PRIMARY KEY,
        factory_id    TEXT NOT NULL REFERENCES factories(id),
        content_hash  TEXT NOT NULL,
        root          TEXT NOT NULL,
        git_commit    TEXT,
        tree          TEXT NOT NULL,
        created_at    INTEGER NOT NULL,
        UNIQUE (factory_id, content_hash)
    );
    CREATE TABLE runner_endpoints_4 (
        factory_id    TEXT NOT NULL REFERENCES factories(id),
        name          TEXT NOT NULL,
        provider      TEXT NOT NULL,
        capabilities  TEXT NOT NULL DEFAULT '{}',
        shared        INTEGER NOT NULL DEFAULT 0,
        created_at    INTEGER NOT NULL,
        PRIMARY KEY (factory_id, name)
    );
    CREATE TABLE runner_tokens (
        id          INTEGER PRIMARY KEY,
        token_hash  TEXT NOT NULL UNIQUE,
        env_name    TEXT NOT NULL,
        kind        TEXT NOT NULL CHECK (kind IN ('endpoint', 'shared')),
        created_at  INTEGER NOT NULL,
        revoked_at  INTEGER
    );
    CREATE TABLE runner_token_endpoints (
        token_id    INTEGER NOT NULL REFERENCES runner_tokens(id),
        factory_id  TEXT NOT NULL,
        name        TEXT NOT NULL,
        PRIMARY KEY (token_id, factory_id, name),
        FOREIGN KEY (factory_id, name) REFERENCES runner_endpoints(factory_id, name)
    );
    CREATE INDEX runner_token_endpoints_by_endpoint ON runner_token_endpoints (factory_id, name);
    CREATE TABLE executors_4 (
        factory_id  TEXT REFERENCES factories(id),
        harness     TEXT NOT NULL,
        argv        TEXT NOT NULL,
        updated_by  TEXT NOT NULL,
        updated_at  INTEGER NOT NULL
    );
    CREATE UNIQUE INDEX executors_key ON executors_4 (ifnull(factory_id, ''), harness);
";

/// Phase 5: intake. Deliveries, each run's origin, and `solo` visits for an automation that
/// targets a worker other than the foreman. `stage_visits` is rebuilt to widen its `mode` check.
const MIGRATION_5: &str = "
    CREATE TABLE webhook_deliveries (
        id           TEXT PRIMARY KEY,
        factory_id   TEXT NOT NULL REFERENCES factories(id),
        source_kind  TEXT NOT NULL CHECK (source_kind IN ('webhook', 'provider')),
        source       TEXT NOT NULL,
        event        TEXT NOT NULL,
        delivery_id  TEXT,
        duplicate    INTEGER NOT NULL DEFAULT 0,
        status       TEXT NOT NULL
            CHECK (status IN ('dispatched', 'no-match', 'duplicate', 'disabled', 'unsupported', 'failed')),
        detail       TEXT,
        title        TEXT,
        matches      TEXT NOT NULL DEFAULT '[]',
        run_ids      TEXT NOT NULL DEFAULT '[]',
        received_at  INTEGER NOT NULL
    );
    CREATE INDEX webhook_deliveries_by_factory ON webhook_deliveries (factory_id, received_at);
    CREATE INDEX webhook_deliveries_by_key ON webhook_deliveries (factory_id, source_kind, source, delivery_id);
    ALTER TABLE runs ADD COLUMN origin TEXT;
    CREATE TABLE stage_visits_5 (
        id           INTEGER PRIMARY KEY,
        run_id       TEXT NOT NULL REFERENCES runs(id),
        seq          INTEGER NOT NULL,
        scope        INTEGER NOT NULL,
        scope_name   TEXT NOT NULL,
        stage        TEXT NOT NULL,
        worker       TEXT NOT NULL,
        runner       TEXT,
        mode         TEXT NOT NULL CHECK (mode IN ('inline', 'child', 'scope', 'start', 'solo')),
        status       TEXT NOT NULL
            CHECK (status IN ('active', 'gated', 'routing', 'done', 'failed', 'cancelled')),
        outputs      TEXT,
        artifacts    TEXT NOT NULL DEFAULT '[]',
        next         TEXT,
        routings     INTEGER NOT NULL DEFAULT 0,
        attempts     INTEGER NOT NULL DEFAULT 0,
        created_at   INTEGER NOT NULL,
        finished_at  INTEGER,
        UNIQUE (run_id, seq)
    );
    INSERT INTO stage_visits_5 SELECT id, run_id, seq, scope, scope_name, stage, worker, runner, mode, status,
        outputs, artifacts, next, routings, attempts, created_at, finished_at FROM stage_visits;
    DROP TABLE stage_visits;
    ALTER TABLE stage_visits_5 RENAME TO stage_visits;
";

/// Phase 6: scores. `scorer_samples` holds one sampling decision for each run, visit (none for a
/// task scorer) and scorer, so asking again never draws again; `scores` holds a judge's accepted
/// label. `sessions` is rebuilt so a task scorer's session needs no visit. `scored_at` marks the
/// visits and runs the scorer client has asked about; rows from before this phase count as asked.
const MIGRATION_6: &str = "
    CREATE TABLE scorer_samples (
        id             TEXT PRIMARY KEY,
        factory_id     TEXT NOT NULL REFERENCES factories(id),
        run_id         TEXT NOT NULL REFERENCES runs(id),
        visit_id       INTEGER REFERENCES stage_visits(id),
        scorer         TEXT NOT NULL,
        slug           TEXT NOT NULL,
        target         TEXT NOT NULL CHECK (target IN ('stage', 'worker', 'task')),
        sampling_rate  REAL NOT NULL,
        draw           REAL NOT NULL,
        sampled        INTEGER NOT NULL,
        labels         TEXT NOT NULL,
        passing_score  REAL NOT NULL,
        session_id     TEXT,
        status         TEXT NOT NULL CHECK (status IN ('skipped', 'queued', 'scored', 'failed', 'cancelled')),
        error          TEXT,
        requested_by   TEXT NOT NULL,
        created_at     INTEGER NOT NULL
    );
    CREATE UNIQUE INDEX scorer_samples_key ON scorer_samples (run_id, ifnull(visit_id, 0), scorer);
    CREATE TABLE scores (
        id             TEXT PRIMARY KEY,
        factory_id     TEXT NOT NULL REFERENCES factories(id),
        run_id         TEXT NOT NULL REFERENCES runs(id),
        visit_id       INTEGER REFERENCES stage_visits(id),
        sample_id      TEXT NOT NULL UNIQUE REFERENCES scorer_samples(id),
        scorer         TEXT NOT NULL,
        label          TEXT NOT NULL,
        score          REAL NOT NULL,
        passing_score  REAL NOT NULL,
        passed         INTEGER NOT NULL,
        session_id     TEXT NOT NULL,
        created_at     INTEGER NOT NULL
    );
    CREATE INDEX scores_by_run ON scores (run_id);
    ALTER TABLE stage_visits ADD COLUMN scored_at INTEGER;
    UPDATE stage_visits SET scored_at = created_at;
    ALTER TABLE runs ADD COLUMN scored_at INTEGER;
    UPDATE runs SET scored_at = created_at;
    CREATE TABLE sessions_6 (
        id                TEXT PRIMARY KEY,
        run_id            TEXT NOT NULL REFERENCES runs(id),
        visit_id          INTEGER REFERENCES stage_visits(id),
        kind              TEXT NOT NULL CHECK (kind IN ('stage', 'routing', 'scorer')),
        runner            TEXT,
        status            TEXT NOT NULL
            CHECK (status IN ('ready', 'preparing', 'running', 'finished', 'failed', 'cancelled')),
        attempt           INTEGER NOT NULL DEFAULT 0,
        packet            TEXT NOT NULL,
        secrets           TEXT NOT NULL DEFAULT '[]',
        lease_id          TEXT UNIQUE,
        lease_expires_at  INTEGER,
        machine_id        TEXT,
        exit_code         INTEGER,
        result            TEXT,
        error             TEXT,
        created_at        INTEGER NOT NULL,
        claimed_at        INTEGER,
        finished_at       INTEGER,
        runner_spec       TEXT,
        placement         TEXT,
        started_at        INTEGER,
        factory_id        TEXT REFERENCES factories(id)
    );
    INSERT INTO sessions_6 SELECT id, run_id, visit_id, kind, runner, status, attempt, packet, secrets, lease_id,
        lease_expires_at, machine_id, exit_code, result, error, created_at, claimed_at, finished_at, runner_spec,
        placement, started_at, factory_id FROM sessions;
    DROP TABLE sessions;
    ALTER TABLE sessions_6 RENAME TO sessions;
    CREATE INDEX sessions_ready ON sessions (status, created_at);
    CREATE INDEX sessions_ready_by_factory ON sessions (status, factory_id, created_at);
";

/// Phase 7: benchmarks. One row for each trial: the run it started, what it pinned, and what it
/// ran (the factory revision, each harness's executor argv, each runner's image), so two trials
/// can be compared. `judge` is the correctness judge's model and runner, resolved when the trial
/// started. `correctness` is the judge's `pass` or `fail` once it is stored.
const MIGRATION_7: &str = "
    CREATE TABLE benchmark_trials (
        id              TEXT PRIMARY KEY,
        factory_id      TEXT NOT NULL REFERENCES factories(id),
        suite           TEXT NOT NULL,
        suite_name      TEXT NOT NULL,
        task            TEXT NOT NULL,
        configuration   TEXT NOT NULL,
        run_id          TEXT NOT NULL UNIQUE REFERENCES runs(id),
        starting_refs   TEXT NOT NULL,
        factory_commit  TEXT,
        snapshot_hash   TEXT NOT NULL,
        factory_ref     TEXT,
        executors       TEXT NOT NULL,
        runners         TEXT NOT NULL,
        judge           TEXT NOT NULL,
        correctness     TEXT CHECK (correctness IN ('pass', 'fail')),
        created_at      INTEGER NOT NULL
    );
    CREATE INDEX benchmark_trials_by_suite ON benchmark_trials (factory_id, suite, created_at);
";

/// Migration 8: time a run spends waiting at a gate does not count against
/// `maxWallClockMinutes`. `gated_since` is set while the run is gated; `gated_ms` holds the
/// waits that have ended.
const MIGRATION_8: &str = "
    ALTER TABLE runs ADD COLUMN gated_ms INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE runs ADD COLUMN gated_since INTEGER;
    UPDATE runs SET gated_since = updated_at WHERE status = 'gated';
";

/// Migration 9: the repository changes a visit's session committed, as its runner sent them,
/// cut at [`crate::runs::DIFF_CAP`].
const MIGRATION_9: &str = "
    ALTER TABLE stage_visits ADD COLUMN diff TEXT;
";

/// Migration 10: `scorers_kept` marks runs whose snapshot holds their scorers, even none, so
/// scoring never reads the live tree for them. `scoring_blocked` says why the scorers of an
/// older run could not be read, until they can.
const MIGRATION_10: &str = "
    ALTER TABLE runs ADD COLUMN scorers_kept INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE runs ADD COLUMN scoring_blocked TEXT;
";

/// Migration 11 (phase 11, the fleet console): the audit log of writes made through the API,
/// links to other forges, and `superseded_at` so `rescoreRun` keeps an earlier decision for
/// history. Only a decision that is not superseded is unique per run, visit and scorer.
const MIGRATION_11: &str = "
    CREATE TABLE audit_events (
        id            INTEGER PRIMARY KEY,
        token_id      TEXT NOT NULL,
        operation_id  TEXT NOT NULL,
        method        TEXT NOT NULL,
        path          TEXT NOT NULL,
        factory_id    TEXT,
        resource      TEXT,
        status        INTEGER NOT NULL,
        created_at    INTEGER NOT NULL
    );
    CREATE INDEX audit_events_by_factory ON audit_events (factory_id, created_at);
    CREATE INDEX audit_events_by_time ON audit_events (created_at);
    CREATE TABLE forge_links (
        id          TEXT PRIMARY KEY,
        label       TEXT NOT NULL,
        url         TEXT NOT NULL,
        created_at  INTEGER NOT NULL,
        updated_at  INTEGER NOT NULL
    );
    ALTER TABLE scorer_samples ADD COLUMN superseded_at INTEGER;
    DROP INDEX scorer_samples_key;
    CREATE UNIQUE INDEX scorer_samples_key ON scorer_samples (run_id, ifnull(visit_id, 0), scorer)
        WHERE superseded_at IS NULL;
";

/// Migration 12 (phase 10, contributions): the code host registry, one contribution per run and
/// target repository, factory changes published as pull requests, and each factory's `git` block.
const MIGRATION_12: &str = "
    CREATE TABLE code_hosts (
        host        TEXT PRIMARY KEY,
        spec        TEXT NOT NULL,
        created_at  INTEGER NOT NULL,
        updated_at  INTEGER NOT NULL
    );
    CREATE TABLE contributions (
        id              TEXT PRIMARY KEY,
        factory_id      TEXT NOT NULL REFERENCES factories(id),
        run_id          TEXT NOT NULL REFERENCES runs(id),
        host            TEXT NOT NULL,
        owner           TEXT NOT NULL,
        name            TEXT NOT NULL,
        mode            TEXT NOT NULL,
        mode_reason     TEXT,
        head_owner      TEXT,
        branch          TEXT NOT NULL,
        base            TEXT,
        head_commit     TEXT,
        pr_number       INTEGER,
        pr_url          TEXT,
        pr_title        TEXT,
        pr_body         TEXT,
        pr_wanted       INTEGER NOT NULL DEFAULT 0,
        pr_options      TEXT,
        state           TEXT NOT NULL,
        detail          TEXT,
        branch_deleted  INTEGER NOT NULL DEFAULT 0,
        checked_at      INTEGER,
        created_at      INTEGER NOT NULL,
        updated_at      INTEGER NOT NULL,
        UNIQUE (run_id, host, owner, name)
    );
    CREATE INDEX contributions_by_factory ON contributions (factory_id, created_at);
    CREATE INDEX contributions_by_target ON contributions (host, owner, name, state);
    CREATE TABLE factory_changes (
        id              TEXT PRIMARY KEY,
        factory_id      TEXT NOT NULL REFERENCES factories(id),
        branch          TEXT NOT NULL,
        base            TEXT NOT NULL,
        head_commit     TEXT,
        published_commit TEXT,
        pr_number       INTEGER,
        pr_url          TEXT,
        title           TEXT,
        state           TEXT NOT NULL,
        detail          TEXT,
        checked_at      INTEGER,
        created_at      INTEGER NOT NULL,
        updated_at      INTEGER NOT NULL
    );
    CREATE INDEX factory_changes_by_factory ON factory_changes (factory_id, created_at);
    ALTER TABLE factories ADD COLUMN git TEXT;
";

/// The factory id an existing install's rows move under.
pub const DEFAULT_FACTORY: &str = "default";

/// Who sets forge-wide executor rows from the environment.
pub const EXECUTORS_ENV: &str = "FORGE_EXECUTORS";

/// Moves a phase 4 database under factories. `bootstrap` is `FORGE_FACTORY`, used as the
/// `default` factory's directory when no run records one.
/// Migration 13: a snapshot that runs of more than one factory shared before migration 4 was
/// filed under one of them. Each other factory gets its own copy (or its own row with the same
/// content, when it has one), and its runs point to it.
fn migrate_13(tx: &rusqlite::Transaction) -> Result<(), DbError> {
    let pairs: Vec<(String, i64)> = {
        let mut st = tx.prepare(
            "SELECT DISTINCT r.factory_id, r.snapshot_id FROM runs r
             JOIN factory_snapshots s ON s.id = r.snapshot_id
             WHERE r.factory_id IS NOT NULL AND s.factory_id != r.factory_id
             ORDER BY r.factory_id, r.snapshot_id",
        )?;
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?
    };
    for (factory, snapshot) in pairs {
        let own: Option<i64> = tx
            .query_row(
                "SELECT o.id FROM factory_snapshots o JOIN factory_snapshots s ON s.content_hash = o.content_hash
                 WHERE s.id = ?1 AND o.factory_id = ?2",
                params![snapshot, factory],
                |r| r.get(0),
            )
            .optional()?;
        let id = match own {
            Some(id) => id,
            None => {
                tx.execute(
                    "INSERT INTO factory_snapshots (factory_id, content_hash, root, git_commit, tree, created_at)
                     SELECT ?2, content_hash, root, git_commit, tree, created_at FROM factory_snapshots WHERE id = ?1",
                    params![snapshot, factory],
                )?;
                tx.last_insert_rowid()
            }
        };
        tx.execute(
            "UPDATE runs SET snapshot_id = ?3 WHERE factory_id = ?1 AND snapshot_id = ?2",
            params![factory, snapshot, id],
        )?;
    }
    Ok(())
}

fn migrate_4(tx: &rusqlite::Transaction, bootstrap: Option<&Path>) -> Result<(), DbError> {
    let had_data: i64 = tx.query_row(
        "SELECT (SELECT COUNT(*) FROM operator_tokens) + (SELECT COUNT(*) FROM runner_endpoints)
              + (SELECT COUNT(*) FROM runs) + (SELECT COUNT(*) FROM executors)",
        [],
        |r| r.get(0),
    )?;
    tx.execute_batch(MIGRATION_4)?;
    let now = now_ms();
    // Each distinct root that runs recorded, oldest first.
    let roots: Vec<String> = {
        let mut st = tx.prepare("SELECT factory_root FROM runs GROUP BY factory_root ORDER BY MIN(created_at)")?;
        st.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?
    };
    let mut ids: Vec<(String, String)> = Vec::new();
    if roots.is_empty() {
        if had_data > 0 {
            let source = bootstrap
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|| ".".into());
            ids.push((DEFAULT_FACTORY.to_string(), source));
        }
    } else {
        for (i, root) in roots.iter().enumerate() {
            let id = if i == 0 {
                DEFAULT_FACTORY.to_string()
            } else {
                format!("{DEFAULT_FACTORY}-{}", i + 1)
            };
            if i > 0 {
                tracing::warn!("migration 4: runs used more than one factory root; {root} becomes factory `{id}`");
                eprintln!("forge serve: runs used more than one factory root; {root} becomes factory `{id}`");
            }
            ids.push((id, root.clone()));
        }
    }
    for (id, root) in &ids {
        let source = crate::factories::absolute(Path::new(root))
            .to_string_lossy()
            .into_owned();
        let name = crate::factories::display_name(Path::new(&source)).unwrap_or_else(|| id.clone());
        tx.execute(
            "INSERT INTO factories (id, display_name, source, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)",
            params![id, name, source, now],
        )?;
        tx.execute(
            "UPDATE runs SET factory_id = ?1 WHERE factory_root = ?2",
            params![id, root],
        )?;
    }
    tx.execute_batch(
        "UPDATE sessions SET factory_id = (SELECT factory_id FROM runs WHERE runs.id = sessions.run_id);",
    )?;
    if let Some((first, _)) = ids.first() {
        // A snapshot belongs to the factory of the runs that use it; one with no run to the first.
        // A snapshot that runs of several roots shared is copied for the others by migration 13.
        tx.execute(
            "INSERT INTO factory_snapshots_4 (id, factory_id, content_hash, root, git_commit, tree, created_at)
             SELECT s.id, COALESCE((SELECT r.factory_id FROM runs r WHERE r.snapshot_id = s.id LIMIT 1), ?1),
                    s.content_hash, s.root, s.git_commit, s.tree, s.created_at
             FROM factory_snapshots s",
            [first],
        )?;
        tx.execute(
            "INSERT INTO runner_endpoints_4 (factory_id, name, provider, capabilities, created_at)
             SELECT ?1, name, provider, capabilities, created_at FROM runner_endpoints",
            [first],
        )?;
        tx.execute(
            "INSERT INTO runner_tokens (token_hash, env_name, kind, created_at)
             SELECT token_hash, env_name, 'endpoint', created_at FROM runner_endpoints
             WHERE token_hash IS NOT NULL AND revoked_at IS NULL",
            [],
        )?;
        tx.execute(
            "INSERT INTO runner_token_endpoints (token_id, factory_id, name)
             SELECT t.id, ?1, e.name FROM runner_endpoints e JOIN runner_tokens t ON t.token_hash = e.token_hash
             WHERE e.revoked_at IS NULL",
            [first],
        )?;
        // Rows FORGE_EXECUTORS set become forge-wide defaults; rows an operator set stay with
        // the factory they were set for.
        tx.execute(
            "INSERT INTO executors_4 (factory_id, harness, argv, updated_by, updated_at)
             SELECT CASE WHEN updated_by = ?2 THEN NULL ELSE ?1 END, harness, argv, updated_by, updated_at
             FROM executors",
            params![first, EXECUTORS_ENV],
        )?;
        let machines: Vec<(String, String)> = {
            let mut st = tx.prepare("SELECT id, names FROM runner_machines")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<_, _>>()?
        };
        for (id, names) in machines {
            let names: Vec<String> = serde_json::from_str(&names).unwrap_or_default();
            let pairs: Vec<serde_json::Value> = names
                .iter()
                .map(|n| serde_json::json!({ "factory": first, "name": n }))
                .collect();
            tx.execute(
                "UPDATE runner_machines SET names = ?2 WHERE id = ?1",
                params![id, serde_json::Value::Array(pairs).to_string()],
            )?;
        }
    } else {
        tx.execute_batch("INSERT INTO executors_4 (factory_id, harness, argv, updated_by, updated_at) SELECT NULL, harness, argv, updated_by, updated_at FROM executors;")?;
    }
    tx.execute_batch(
        "DROP TABLE factory_snapshots;
         ALTER TABLE factory_snapshots_4 RENAME TO factory_snapshots;
         DROP TABLE runner_endpoints;
         ALTER TABLE runner_endpoints_4 RENAME TO runner_endpoints;
         DROP TABLE executors;
         ALTER TABLE executors_4 RENAME TO executors;",
    )?;
    Ok(())
}

/// An admin or operator token row.
#[derive(Debug, Clone)]
pub struct OperatorToken {
    pub hash: String,
    /// `None` for the admin token.
    pub factories: Option<Vec<String>>,
    pub created_at: String,
    pub revoked_at: Option<String>,
}

impl OperatorToken {
    /// The id shown to people: the first 12 hex digits of the hash.
    pub fn id(&self) -> &str {
        &self.hash[..self.hash.len().min(12)]
    }
}

/// A row of `factories`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FactoryRow {
    pub id: String,
    pub display_name: String,
    pub source: String,
    pub enabled: bool,
    pub created_at: i64,
    pub updated_at: i64,
    pub removed_at: Option<i64>,
    /// The `git` block `putFactory` set (phase 10), as JSON.
    pub git: Option<String>,
}

pub const FACTORY_COLS: &str = "id, display_name, source, enabled, created_at, updated_at, removed_at, git";

pub fn factory_row(r: &rusqlite::Row) -> rusqlite::Result<FactoryRow> {
    Ok(FactoryRow {
        id: r.get(0)?,
        display_name: r.get(1)?,
        source: r.get(2)?,
        enabled: r.get(3)?,
        created_at: r.get(4)?,
        updated_at: r.get(5)?,
        removed_at: r.get(6)?,
        git: r.get(7)?,
    })
}

pub struct Db {
    conn: Connection,
}

impl Db {
    pub fn open(path: &Path) -> Result<Db, DbError> {
        Db::open_with(path, None)
    }

    /// Opens the database. `bootstrap` is `FORGE_FACTORY`, which migration 4 uses when a phase 4
    /// database has no run that records its factory's directory.
    pub fn open_with(path: &Path, bootstrap: Option<&Path>) -> Result<Db, DbError> {
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.busy_timeout(std::time::Duration::ZERO)?;
        conn.pragma_update(None, "locking_mode", "EXCLUSIVE")?;
        // Off while migrating, so a table can be rebuilt under its references; checked after.
        conn.pragma_update(None, "foreign_keys", "OFF")?;
        // The first write transaction takes the exclusive lock; locking_mode keeps it.
        match conn.execute_batch("BEGIN EXCLUSIVE; CREATE TABLE IF NOT EXISTS schema_migrations (version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))); COMMIT;") {
            Ok(()) => {}
            Err(rusqlite::Error::SqliteFailure(e, _))
                if matches!(e.code, rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked) =>
            {
                return Err(DbError::Locked(path.display().to_string()));
            }
            Err(e) => return Err(e.into()),
        }
        let mut db = Db { conn };
        db.migrate(bootstrap)?;
        db.conn.pragma_update(None, "foreign_keys", "ON")?;
        Ok(db)
    }

    /// Writes a database at the phase 4 schema (version 3), for tests of migration 4.
    #[doc(hidden)]
    pub fn create_phase_4(path: &Path) -> Result<Connection, DbError> {
        let conn = Connection::open(path)?;
        conn.execute_batch("CREATE TABLE IF NOT EXISTS schema_migrations (version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')));")?;
        for (version, sql) in MIGRATIONS {
            conn.execute_batch(sql)?;
            conn.execute("INSERT INTO schema_migrations (version) VALUES (?1)", params![version])?;
        }
        Ok(conn)
    }

    fn migrate(&mut self, bootstrap: Option<&Path>) -> Result<(), DbError> {
        let tx = self.conn.transaction()?;
        let current: i64 = tx.query_row("SELECT COALESCE(MAX(version), 0) FROM schema_migrations", [], |r| {
            r.get(0)
        })?;
        for (version, sql) in MIGRATIONS {
            if *version > current {
                tx.execute_batch(sql)?;
                tx.execute("INSERT INTO schema_migrations (version) VALUES (?1)", params![version])?;
            }
        }
        if current < 4 {
            migrate_4(&tx, bootstrap)?;
            tx.execute("INSERT INTO schema_migrations (version) VALUES (4)", [])?;
        }
        if current < 5 {
            tx.execute_batch(MIGRATION_5)?;
            tx.execute("INSERT INTO schema_migrations (version) VALUES (5)", [])?;
        }
        if current < 6 {
            tx.execute_batch(MIGRATION_6)?;
            tx.execute("INSERT INTO schema_migrations (version) VALUES (6)", [])?;
        }
        if current < 7 {
            tx.execute_batch(MIGRATION_7)?;
            tx.execute("INSERT INTO schema_migrations (version) VALUES (7)", [])?;
        }
        if current < 8 {
            tx.execute_batch(MIGRATION_8)?;
            tx.execute("INSERT INTO schema_migrations (version) VALUES (8)", [])?;
        }
        if current < 9 {
            tx.execute_batch(MIGRATION_9)?;
            tx.execute("INSERT INTO schema_migrations (version) VALUES (9)", [])?;
        }
        if current < 10 {
            tx.execute_batch(MIGRATION_10)?;
            tx.execute("INSERT INTO schema_migrations (version) VALUES (10)", [])?;
        }
        if current < 11 {
            tx.execute_batch(MIGRATION_11)?;
            tx.execute("INSERT INTO schema_migrations (version) VALUES (11)", [])?;
        }
        if current < 12 {
            tx.execute_batch(MIGRATION_12)?;
            tx.execute("INSERT INTO schema_migrations (version) VALUES (12)", [])?;
        }
        if current < 13 {
            migrate_13(&tx)?;
            tx.execute("INSERT INTO schema_migrations (version) VALUES (13)", [])?;
        }
        if current < 14 {
            tx.execute_batch(
                "CREATE TABLE github_poll_state (
                     factory_id   TEXT NOT NULL REFERENCES factories(id),
                     factory_root TEXT NOT NULL,
                     repository   TEXT NOT NULL,
                     enabled_at   INTEGER NOT NULL,
                     scanned_at   INTEGER,
                     PRIMARY KEY (factory_id, factory_root, repository)
                 );",
            )?;
            tx.execute("INSERT INTO schema_migrations (version) VALUES (14)", [])?;
        }
        if current < 15 {
            tx.execute_batch(
                "ALTER TABLE github_poll_state ADD COLUMN issue_generation INTEGER NOT NULL DEFAULT 0;
                 CREATE TABLE github_issue_state (
                     factory_id   TEXT NOT NULL,
                     factory_root TEXT NOT NULL,
                     repository   TEXT NOT NULL,
                     number       INTEGER NOT NULL,
                     state        TEXT NOT NULL,
                     fingerprint  TEXT NOT NULL,
                     revision     INTEGER NOT NULL,
                     PRIMARY KEY (factory_id, factory_root, repository, number),
                     FOREIGN KEY (factory_id, factory_root, repository)
                         REFERENCES github_poll_state(factory_id, factory_root, repository)
                 );",
            )?;
            tx.execute("INSERT INTO schema_migrations (version) VALUES (15)", [])?;
        }
        let broken: Option<String> = tx
            .query_row("SELECT \"table\" FROM pragma_foreign_key_check LIMIT 1", [], |r| {
                r.get(0)
            })
            .optional()?;
        if let Some(t) = broken {
            return Err(DbError::Migration(format!(
                "a migration left a broken reference in `{t}`"
            )));
        }
        tx.commit()?;
        Ok(())
    }

    pub fn schema_version(&self) -> Result<i64, DbError> {
        Ok(self
            .conn
            .query_row("SELECT COALESCE(MAX(version), 0) FROM schema_migrations", [], |r| {
                r.get(0)
            })?)
    }

    pub fn tables(&self) -> Result<Vec<String>, DbError> {
        let mut st = self
            .conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")?;
        let names = st.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
        Ok(names)
    }

    // ---- operator and admin tokens --------------------------------------------------------

    /// Active admin and operator tokens.
    pub fn active_operator_tokens(&self) -> Result<Vec<OperatorToken>, DbError> {
        self.operator_tokens(false)
    }

    /// Admin and operator tokens, with revoked ones when `all`.
    pub fn operator_tokens(&self, all: bool) -> Result<Vec<OperatorToken>, DbError> {
        let mut st = self.conn.prepare(
            "SELECT token_hash, factories, created_at, revoked_at FROM operator_tokens
             WHERE ?1 OR revoked_at IS NULL ORDER BY id",
        )?;
        let rows = st
            .query_map([all], |r| {
                let f: Option<String> = r.get(1)?;
                Ok(OperatorToken {
                    hash: r.get(0)?,
                    factories: f.map(|f| serde_json::from_str(&f).unwrap_or_default()),
                    created_at: r.get(2)?,
                    revoked_at: r.get(3)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// Adds an admin token.
    pub fn add_operator_token(&self, hash: &str, env_name: &str) -> Result<(), DbError> {
        self.add_scoped_token(hash, env_name, None)
    }

    /// Adds an operator token for `factories`, or an admin token for `None`.
    pub fn add_scoped_token(&self, hash: &str, env_name: &str, factories: Option<&[String]>) -> Result<(), DbError> {
        self.conn.execute(
            "INSERT INTO operator_tokens (token_hash, env_name, factories) VALUES (?1, ?2, ?3)",
            params![hash, env_name, factories.map(|f| serde_json::json!(f).to_string())],
        )?;
        Ok(())
    }

    /// Revokes every admin token. Operator tokens stay.
    pub fn revoke_operator_tokens(&self) -> Result<usize, DbError> {
        Ok(self.conn.execute(
            "UPDATE operator_tokens SET revoked_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE revoked_at IS NULL AND factories IS NULL",
            [],
        )?)
    }

    /// Revokes the one active token whose hash starts with `id`.
    pub fn revoke_operator_token(&self, hash: &str) -> Result<usize, DbError> {
        Ok(self.conn.execute(
            "UPDATE operator_tokens SET revoked_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE revoked_at IS NULL AND token_hash = ?1",
            [hash],
        )?)
    }

    /// The connection, for the run engine. Callers keep `forge serve` the only writer.
    pub fn conn(&mut self) -> &mut Connection {
        &mut self.conn
    }

    /// The connection, for reads outside a transaction.
    pub fn conn_ref(&self) -> &Connection {
        &self.conn
    }

    // ---- factories -----------------------------------------------------------------------

    pub fn factory(&self, id: &str) -> Result<Option<FactoryRow>, DbError> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {FACTORY_COLS} FROM factories WHERE id = ?1"),
                [id],
                factory_row,
            )
            .optional()?)
    }

    /// Factories that are not removed, by id.
    pub fn factories(&self) -> Result<Vec<FactoryRow>, DbError> {
        let mut st = self.conn.prepare(&format!(
            "SELECT {FACTORY_COLS} FROM factories WHERE removed_at IS NULL ORDER BY id"
        ))?;
        let rows = st.query_map([], factory_row)?.collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// Inserts or updates a factory's directory and display name, and sets it enabled.
    pub fn upsert_factory(&self, id: &str, display_name: &str, source: &str) -> Result<(), DbError> {
        let now = now_ms();
        self.conn.execute(
            "INSERT INTO factories (id, display_name, source, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)
             ON CONFLICT (id) DO UPDATE SET display_name = excluded.display_name, source = excluded.source,
                 updated_at = excluded.updated_at",
            params![id, display_name, source, now],
        )?;
        Ok(())
    }

    // ---- runner endpoints and tokens ---------------------------------------------------------

    /// The endpoints a runner token is bound to, as `(factory, name, provider)`. Endpoints of a
    /// removed factory do not count.
    pub fn runner_endpoints_for(&self, hash: &str) -> Result<Vec<(String, String, String)>, DbError> {
        let mut st = self.conn.prepare(
            "SELECT b.factory_id, b.name, e.provider
             FROM runner_tokens t
             JOIN runner_token_endpoints b ON b.token_id = t.id
             JOIN runner_endpoints e ON e.factory_id = b.factory_id AND e.name = b.name
             JOIN factories f ON f.id = b.factory_id
             WHERE t.token_hash = ?1 AND t.revoked_at IS NULL AND f.removed_at IS NULL
             ORDER BY b.factory_id, b.name",
        )?;
        let rows = st
            .query_map([hash], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// Whether an endpoint exists and has its own active token.
    pub fn has_runner_endpoint(&self, factory: &str, name: &str) -> Result<bool, DbError> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM runner_token_endpoints b JOIN runner_tokens t ON t.id = b.token_id
             WHERE b.factory_id = ?1 AND b.name = ?2 AND t.kind = 'endpoint' AND t.revoked_at IS NULL",
            params![factory, name],
            |r| r.get::<_, i64>(0),
        )? > 0)
    }

    /// Every runner endpoint, as `(factory, name, provider)`.
    pub fn runner_endpoint_providers(&self) -> Result<Vec<(String, String, String)>, DbError> {
        let mut st = self
            .conn
            .prepare("SELECT factory_id, name, provider FROM runner_endpoints ORDER BY factory_id, name")?;
        let rows = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// Adds an endpoint with no token of its own, unless one of that name exists.
    pub fn ensure_runner_endpoint(&self, factory: &str, name: &str, provider: &str) -> Result<(), DbError> {
        self.conn.execute(
            "INSERT INTO runner_endpoints (factory_id, name, provider, shared, created_at) VALUES (?1, ?2, ?3, 0, ?4)
             ON CONFLICT (factory_id, name) DO NOTHING",
            params![factory, name, provider, now_ms()],
        )?;
        Ok(())
    }

    /// The program (the first element of the argv) of every executor row, forge-wide or in a
    /// factory, sorted and without repeats.
    pub fn executor_programs(&self) -> Result<Vec<String>, DbError> {
        let mut st = self.conn.prepare("SELECT argv FROM executors")?;
        let mut out: Vec<String> = st
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?
            .iter()
            .filter_map(|a| serde_json::from_str::<Vec<String>>(a).ok()?.into_iter().next())
            .filter(|p| !p.trim().is_empty())
            .collect();
        out.sort();
        out.dedup();
        Ok(out)
    }

    /// Creates or replaces an endpoint's own token. See [`put_runner_endpoint_tx`].
    pub fn put_runner_endpoint(
        &mut self,
        factory: &str,
        name: &str,
        provider: &str,
        hash: &str,
        env_name: &str,
    ) -> Result<(), DbError> {
        let tx = self.conn.transaction()?;
        put_runner_endpoint_tx(&tx, factory, name, provider, None, hash, Some(env_name), true, now_ms())?;
        tx.commit()?;
        Ok(())
    }

    // ---- executors -------------------------------------------------------------------------

    /// Sets the forge-wide argv for a harness type now.
    pub fn put_executor(&self, harness: &str, argv: &[String], updated_by: &str) -> Result<(), DbError> {
        self.put_executor_at(None, harness, argv, updated_by, now_ms())
    }

    /// Sets the argv for a harness type, or `default`, in one factory or forge-wide (`None`).
    pub fn put_executor_at(
        &self,
        factory: Option<&str>,
        harness: &str,
        argv: &[String],
        updated_by: &str,
        at: i64,
    ) -> Result<(), DbError> {
        self.conn.execute(
            "DELETE FROM executors WHERE ifnull(factory_id, '') = ifnull(?1, '') AND harness = ?2",
            params![factory, harness],
        )?;
        self.conn.execute(
            "INSERT INTO executors (factory_id, harness, argv, updated_by, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![factory, harness, serde_json::to_string(argv).unwrap(), updated_by, at],
        )?;
        Ok(())
    }

    /// Who last set a harness type's forge-wide argv, when it has a row.
    pub fn executor_updated_by(&self, harness: &str) -> Result<Option<String>, DbError> {
        Ok(self
            .conn
            .query_row(
                "SELECT updated_by FROM executors WHERE factory_id IS NULL AND harness = ?1",
                params![harness],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Forge-wide executor rows, by harness type.
    pub fn executors(&self) -> Result<Vec<(String, Vec<String>)>, DbError> {
        self.executors_in(None)
    }

    /// One factory's own executor rows, or the forge-wide ones for `None`, by harness type.
    pub fn executors_in(&self, factory: Option<&str>) -> Result<Vec<(String, Vec<String>)>, DbError> {
        let mut st = self.conn.prepare(
            "SELECT harness, argv FROM executors WHERE ifnull(factory_id, '') = ifnull(?1, '') ORDER BY harness",
        )?;
        let rows = st
            .query_map([factory], |r| {
                let argv: String = r.get(1)?;
                Ok((r.get(0)?, serde_json::from_str(&argv).unwrap_or_default()))
            })?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }
}

/// What [`put_runner_endpoint_tx`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointPut {
    pub shared: bool,
    /// Whether the endpoint got a new token of its own (`hash`), which stopped the old one.
    pub rotated: bool,
    /// The variable the endpoint's token is read from.
    pub env_name: String,
}

/// Creates or updates the endpoint `(factory, name)`. Its own token is kept unless `rotate` is
/// set or it has none that works; then `hash` becomes its token and the old one stops working.
/// `shared` is kept when `None`, and `env_name` when `None` (a new token defaults to
/// [`crate::tokens::RUNNER_ENV`]). Turning `shared` off removes the endpoint from every shared
/// token.
#[allow(clippy::too_many_arguments)]
pub fn put_runner_endpoint_tx(
    tx: &rusqlite::Transaction,
    factory: &str,
    name: &str,
    provider: &str,
    shared: Option<bool>,
    hash: &str,
    env_name: Option<&str>,
    rotate: bool,
    now: i64,
) -> Result<EndpointPut, rusqlite::Error> {
    let current: Option<(i64, String)> = tx
        .query_row(
            "SELECT t.id, t.env_name FROM runner_token_endpoints b JOIN runner_tokens t ON t.id = b.token_id
             WHERE b.factory_id = ?1 AND b.name = ?2 AND t.kind = 'endpoint' AND t.revoked_at IS NULL
             ORDER BY t.id DESC LIMIT 1",
            params![factory, name],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let keep = current.filter(|_| !rotate);
    tx.execute(
        "INSERT INTO runner_endpoints (factory_id, name, provider, shared, created_at) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (factory_id, name) DO UPDATE SET provider = excluded.provider,
             shared = CASE WHEN ?6 THEN excluded.shared ELSE runner_endpoints.shared END,
             created_at = excluded.created_at",
        params![factory, name, provider, shared.unwrap_or(false), now, shared.is_some()],
    )?;
    // The endpoint's own token stops working when it is replaced.
    if keep.is_none() {
        tx.execute(
            "UPDATE runner_tokens SET revoked_at = ?3
             WHERE revoked_at IS NULL AND kind = 'endpoint'
               AND id IN (SELECT token_id FROM runner_token_endpoints WHERE factory_id = ?1 AND name = ?2)",
            params![factory, name, now],
        )?;
    }
    let shared_now: bool = tx.query_row(
        "SELECT shared FROM runner_endpoints WHERE factory_id = ?1 AND name = ?2",
        params![factory, name],
        |r| r.get(0),
    )?;
    if !shared_now {
        unshare_endpoint(tx, factory, name)?;
    } else {
        // A shared token serves one provider; a provider change takes the endpoint out of it.
        tx.execute(
            "DELETE FROM runner_token_endpoints
             WHERE factory_id = ?1 AND name = ?2
               AND token_id IN (SELECT t.id FROM runner_tokens t WHERE t.kind = 'shared' AND EXISTS (
                   SELECT 1 FROM runner_token_endpoints b2 JOIN runner_endpoints e2
                     ON e2.factory_id = b2.factory_id AND e2.name = b2.name
                   WHERE b2.token_id = t.id AND e2.provider <> ?3))",
            params![factory, name, provider],
        )?;
    }
    if let Some((id, old_env)) = keep {
        let env_name = env_name.map(str::to_string).unwrap_or(old_env);
        tx.execute(
            "UPDATE runner_tokens SET env_name = ?2 WHERE id = ?1",
            params![id, env_name],
        )?;
        return Ok(EndpointPut {
            shared: shared_now,
            rotated: false,
            env_name,
        });
    }
    let env_name = env_name.unwrap_or(crate::tokens::RUNNER_ENV).to_string();
    tx.execute(
        "INSERT INTO runner_tokens (token_hash, env_name, kind, created_at) VALUES (?1, ?2, 'endpoint', ?3)",
        params![hash, env_name, now],
    )?;
    let id = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO runner_token_endpoints (token_id, factory_id, name) VALUES (?1, ?2, ?3)",
        params![id, factory, name],
    )?;
    Ok(EndpointPut {
        shared: shared_now,
        rotated: true,
        env_name,
    })
}

/// Takes an endpoint out of every shared token. A shared token left with no endpoint is revoked.
pub fn unshare_endpoint(tx: &rusqlite::Transaction, factory: &str, name: &str) -> Result<(), rusqlite::Error> {
    tx.execute(
        "DELETE FROM runner_token_endpoints WHERE factory_id = ?1 AND name = ?2
           AND token_id IN (SELECT id FROM runner_tokens WHERE kind = 'shared')",
        params![factory, name],
    )?;
    tx.execute(
        "UPDATE runner_tokens SET revoked_at = ?1
         WHERE kind = 'shared' AND revoked_at IS NULL
           AND NOT EXISTS (SELECT 1 FROM runner_token_endpoints b WHERE b.token_id = runner_tokens.id)",
        [now_ms()],
    )?;
    Ok(())
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
