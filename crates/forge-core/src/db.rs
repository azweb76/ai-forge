//! `forge.sqlite`: the runtime record. Only `forge serve` opens it.
//!
//! The connection takes SQLite's exclusive lock at startup and keeps it, so a second
//! `forge serve` on the same file is refused instead of interleaving writes.

use rusqlite::{Connection, OpenFlags, params};
use std::path::Path;

/// Each migration runs once, in order, inside one transaction.
const MIGRATIONS: &[(i64, &str)] = &[(
    1,
    "CREATE TABLE operator_tokens (
         id          INTEGER PRIMARY KEY,
         token_hash  TEXT NOT NULL UNIQUE,
         env_name    TEXT NOT NULL,
         created_at  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
         revoked_at  TEXT
     );",
)];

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
}
