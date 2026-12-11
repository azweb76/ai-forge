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
}

pub struct Db {
    conn: Connection,
}

impl Db {
    pub fn open(path: &Path) -> Result<Db, DbError> {
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.busy_timeout(std::time::Duration::ZERO)?;
        conn.pragma_update(None, "locking_mode", "EXCLUSIVE")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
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
        db.migrate()?;
        Ok(db)
    }

    fn migrate(&mut self) -> Result<(), DbError> {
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

    /// Hashes of operator tokens that are not revoked.
    pub fn active_operator_tokens(&self) -> Result<Vec<String>, DbError> {
        let mut st = self
            .conn
            .prepare("SELECT token_hash FROM operator_tokens WHERE revoked_at IS NULL ORDER BY id")?;
        let hashes = st.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
        Ok(hashes)
    }

    pub fn add_operator_token(&self, hash: &str, env_name: &str) -> Result<(), DbError> {
        self.conn.execute(
            "INSERT INTO operator_tokens (token_hash, env_name) VALUES (?1, ?2)",
            params![hash, env_name],
        )?;
        Ok(())
    }

    pub fn revoke_operator_tokens(&self) -> Result<usize, DbError> {
        Ok(self.conn.execute(
            "UPDATE operator_tokens SET revoked_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE revoked_at IS NULL",
            [],
        )?)
    }
    /// The connection, for the run engine. Callers keep `forge serve` the only writer.
    pub fn conn(&mut self) -> &mut Connection {
        &mut self.conn
    }

    /// Runner endpoint names whose token hash matches, with their provider.
    pub fn runner_names_for(&self, hash: &str) -> Result<Vec<(String, String)>, DbError> {
        let mut st = self.conn.prepare(
            "SELECT name, provider FROM runner_endpoints WHERE token_hash = ?1 AND revoked_at IS NULL ORDER BY name",
        )?;
        let rows = st
            .query_map([hash], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// Whether a runner endpoint exists and holds a token.
    pub fn has_runner_endpoint(&self, name: &str) -> Result<bool, DbError> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM runner_endpoints WHERE name = ?1 AND revoked_at IS NULL AND token_hash IS NOT NULL",
            [name],
            |r| r.get::<_, i64>(0),
        )? > 0)
    }

    /// Creates or replaces a runner endpoint and binds `hash` to it.
    pub fn put_runner_endpoint(&self, name: &str, provider: &str, hash: &str, env_name: &str) -> Result<(), DbError> {
        self.conn.execute(
            "INSERT INTO runner_endpoints (name, provider, token_hash, env_name, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (name) DO UPDATE SET provider = excluded.provider, token_hash = excluded.token_hash,
                 env_name = excluded.env_name, created_at = excluded.created_at, revoked_at = NULL",
            params![name, provider, hash, env_name, now_ms()],
        )?;
        Ok(())
    }

    /// Sets the argv for a harness type, or `default`.
    pub fn put_executor(&self, harness: &str, argv: &[String], updated_by: &str) -> Result<(), DbError> {
        self.put_executor_at(harness, argv, updated_by, now_ms())
    }

    /// Sets the argv for a harness type, recording who changed it and when (Unix milliseconds).
    pub fn put_executor_at(&self, harness: &str, argv: &[String], updated_by: &str, at: i64) -> Result<(), DbError> {
        self.conn.execute(
            "INSERT INTO executors (harness, argv, updated_by, updated_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (harness) DO UPDATE SET argv = excluded.argv, updated_by = excluded.updated_by,
                 updated_at = excluded.updated_at",
            params![harness, serde_json::to_string(argv).unwrap(), updated_by, at],
        )?;
        Ok(())
    }

    /// Who last set a harness type's argv, when it has a row.
    pub fn executor_updated_by(&self, harness: &str) -> Result<Option<String>, DbError> {
        Ok(self
            .conn
            .query_row(
                "SELECT updated_by FROM executors WHERE harness = ?1",
                params![harness],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Every executor row, by harness type.
    pub fn executors(&self) -> Result<Vec<(String, Vec<String>)>, DbError> {
        let mut st = self
            .conn
            .prepare("SELECT harness, argv FROM executors ORDER BY harness")?;
        let rows = st
            .query_map([], |r| {
                let argv: String = r.get(1)?;
                Ok((r.get(0)?, serde_json::from_str(&argv).unwrap_or_default()))
            })?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
