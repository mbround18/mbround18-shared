//! SQLite store for `mbr-auth-core`.
//!
//! Sessions, users, challenges, passkeys and recovery codes behind `sqlx`, with embedded
//! migrations. Timestamps are stored as unix milliseconds, JSON as `TEXT`, credential ids as
//! `BLOB`. See `specs/006-auth/data-model.md` §11.2.
//!
//! One file, one process: SQLite is the single-replica choice. Use `mbr-auth-store-postgres`
//! when more than one replica serves logins.

#![forbid(unsafe_code)]

mod challenge;
mod error;
mod health;
mod invitations;
mod passkeys;
mod recovery;
mod session;
mod time;
mod users;

use std::fmt::{self, Write as _};
use std::path::Path;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use mbr_config::types::DatabaseConfig;
use secrecy::ExposeSecret as _;
use sqlx::migrate::{MigrateError, Migrator};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions};
use tempfile::TempDir;

pub use error::ConnectError;

/// The embedded migrations.
pub static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// How long a writer waits on a locked database before `SQLITE_BUSY`.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Every `mbr-auth-core` store port over one SQLite database.
///
/// `Clone` shares the pool. A store built by [`SqliteAuthStore::connect_temp_file`] owns its
/// directory; the file is removed when the last clone is dropped.
#[derive(Clone)]
pub struct SqliteAuthStore {
    pool: SqlitePool,
    tmp: Option<Arc<TempDir>>,
}

impl fmt::Debug for SqliteAuthStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SqliteAuthStore")
            .field("pool", &self.pool)
            .finish_non_exhaustive()
    }
}

impl SqliteAuthStore {
    /// Open the database named by `cfg.url` (`sqlite://path` or `sqlite::memory:`), create it
    /// if missing, switch it to WAL and run the embedded migrations.
    ///
    /// # Errors
    /// The URL does not parse, the file cannot be opened, or a migration fails.
    pub async fn connect(cfg: &DatabaseConfig) -> Result<Self, ConnectError> {
        let store = Self::connect_skip_migrations(cfg).await?;
        store.migrate().await?;
        Ok(store)
    }

    /// [`Self::connect`] without running migrations; call [`Self::migrate`] yourself.
    ///
    /// # Errors
    /// The URL does not parse or the file cannot be opened.
    pub async fn connect_skip_migrations(cfg: &DatabaseConfig) -> Result<Self, ConnectError> {
        let opts = file_options(SqliteConnectOptions::from_str(cfg.url.expose_secret())?);
        let pool = SqlitePoolOptions::new()
            .max_connections(cfg.max_connections)
            .min_connections(cfg.min_connections)
            .acquire_timeout(cfg.acquire_timeout)
            .idle_timeout(cfg.idle_timeout)
            .connect_with(opts)
            .await?;
        Ok(Self::from_pool(pool))
    }

    /// A private in-memory database, migrated, on a single connection.
    ///
    /// # Errors
    /// The connection or a migration fails.
    pub async fn connect_memory() -> Result<Self, ConnectError> {
        let opts = SqliteConnectOptions::new()
            .in_memory(true)
            .foreign_keys(true)
            .busy_timeout(BUSY_TIMEOUT);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .min_connections(1)
            .idle_timeout(None)
            .max_lifetime(None)
            .connect_with(opts)
            .await?;
        let store = Self::from_pool(pool);
        store.migrate().await?;
        Ok(store)
    }

    /// A migrated WAL database in a fresh temporary directory, deleted with the store.
    ///
    /// # Errors
    /// The directory cannot be created, the file cannot be opened or a migration fails.
    pub async fn connect_temp_file() -> Result<Self, ConnectError> {
        let dir = tempfile::tempdir()?;
        let opts = file_options(SqliteConnectOptions::new().filename(dir.path().join("auth.db")));
        let pool = SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(opts)
            .await?;
        let store = Self {
            pool,
            tmp: Some(Arc::new(dir)),
        };
        store.migrate().await?;
        Ok(store)
    }

    /// Wrap an existing pool. Nothing is migrated.
    #[must_use]
    pub const fn from_pool(pool: SqlitePool) -> Self {
        Self { pool, tmp: None }
    }

    /// Run the embedded migrations (idempotent).
    ///
    /// # Errors
    /// A migration fails or the `_sqlx_migrations` history disagrees with the embedded set.
    pub async fn migrate(&self) -> Result<(), MigrateError> {
        MIGRATOR.run(&self.pool).await
    }

    /// The underlying pool.
    #[must_use]
    pub const fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    /// The path of a file-backed store opened through [`Self::connect_temp_file`].
    #[must_use]
    pub fn temp_path(&self) -> Option<&Path> {
        self.tmp.as_ref().map(|d| d.path())
    }

    /// Every row of every table rendered as JSON text, for tests (never log this).
    pub async fn debug_dump(&self) -> String {
        const TABLES: [(&str, &str); 7] = [
            (
                "auth_sessions",
                "json_object('token_hash', token_hash, 'user_id', user_id, 'identity', json(identity), \
                 'provider', provider, 'scope', scope, 'created_at', created_at, 'last_seen', last_seen, \
                 'expires_at', expires_at, 'idle_expires_at', idle_expires_at, 'authz_epoch', authz_epoch, \
                 'refresh_token', refresh_token)",
            ),
            (
                "auth_users",
                "json_object('user_id', user_id, 'identity', json(identity), 'created_at', created_at, \
                 'updated_at', updated_at)",
            ),
            (
                "auth_user_epochs",
                "json_object('user_id', user_id, 'authz_epoch', authz_epoch, 'updated_at', updated_at)",
            ),
            (
                "auth_challenges",
                "json_object('id', id, 'kind', kind, 'user_id', user_id, 'payload', json(payload), \
                 'created_at', created_at, 'expires_at', expires_at)",
            ),
            (
                "auth_passkeys",
                "json_object('credential_id', hex(credential_id), 'user_id', user_id, 'nickname', nickname, \
                 'public_key', json(public_key), 'sign_count', sign_count, 'counter_supported', counter_supported, \
                 'transports', json(transports), 'backup_eligible', backup_eligible, 'backup_state', backup_state, \
                 'aaguid', aaguid, 'created_at', created_at, 'last_used_at', last_used_at, 'cloned_at', cloned_at)",
            ),
            (
                "auth_recovery_codes",
                "json_object('code_hash', code_hash, 'user_id', user_id, 'created_at', created_at, 'used_at', used_at)",
            ),
            (
                "auth_invitations",
                "json_object('user_id', user_id, 'token_hash', token_hash, 'identity', json(identity), \
                 'created_at', created_at, 'expires_at', expires_at)",
            ),
        ];
        let mut out = String::new();
        for (table, object) in TABLES {
            let sql =
                format!("SELECT coalesce(json_group_array(json({object})), '[]') FROM {table}");
            // Table and column names come from the constant table above, never from input.
            let rows: Result<String, sqlx::Error> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
                .fetch_one(&self.pool)
                .await;
            out.push_str(table);
            out.push_str(": ");
            match rows {
                Ok(json) => out.push_str(&json),
                Err(e) => {
                    let _ = write!(out, "<error: {e}>");
                }
            }
            out.push('\n');
        }
        out
    }
}

fn file_options(opts: SqliteConnectOptions) -> SqliteConnectOptions {
    opts.journal_mode(SqliteJournalMode::Wal)
        .busy_timeout(BUSY_TIMEOUT)
        .foreign_keys(true)
        .create_if_missing(true)
}
