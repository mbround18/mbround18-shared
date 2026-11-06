//! [`SqliteStore`]: the same migration and health surface over an embedded database, for tests
//! and single-node tools.

use std::fmt;
use std::path::Path;
use std::str::FromStr as _;
use std::time::Duration;

use mbr_health::{HealthCheck, Status};
use mbr_store_core::Result;
use sqlx::migrate::Migrator;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions};
use sqlx::{Sqlite, Transaction};
use tracing::Instrument as _;

use crate::{ResultExt as _, classify, kind_name};

const READY_TIMEOUT: Duration = Duration::from_secs(2);

/// Pool over one SQLite file (WAL, `foreign_keys = ON`) or an in-memory database.
#[derive(Clone)]
pub struct SqliteStore {
    pool: SqlitePool,
    location: String,
}

impl SqliteStore {
    /// Open (creating if missing) `path` in WAL mode with foreign keys enforced.
    ///
    /// # Errors
    /// The file cannot be created or opened.
    pub async fn connect(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let opts = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .connect_with(opts)
            .await
            .classify()?;
        Ok(Self {
            pool,
            location: path.display().to_string(),
        })
    }

    /// A private in-memory database behind exactly one connection that never closes, so the
    /// data lives as long as the store.
    ///
    /// # Errors
    /// SQLite could not be initialised.
    pub async fn in_memory() -> Result<Self> {
        let opts = SqliteConnectOptions::from_str("sqlite::memory:")
            .classify()?
            .foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .min_connections(1)
            .idle_timeout(None)
            .max_lifetime(None)
            .connect_with(opts)
            .await
            .classify()?;
        Ok(Self {
            pool,
            location: ":memory:".into(),
        })
    }

    /// The pool.
    #[must_use]
    pub const fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    /// Begin a transaction with classification applied.
    ///
    /// # Errors
    /// `Unavailable` when the single connection is busy for too long.
    pub async fn begin(&self) -> Result<Transaction<'static, Sqlite>> {
        self.pool.begin().await.classify()
    }

    /// Apply every pending migration.
    ///
    /// # Errors
    /// `MigrationDrift` when an applied migration changed; the failing statement otherwise.
    pub async fn migrate(&self, m: &Migrator) -> Result<()> {
        let span =
            tracing::info_span!("db.migrate", db.system = "sqlite", db.operation = "MIGRATE");
        async { m.run(&self.pool).await.classify() }
            .instrument(span)
            .await
    }

    /// Apply migrations up to and including `version`.
    ///
    /// # Errors
    /// As [`Self::migrate`].
    pub async fn migrate_to(&self, m: &Migrator, version: i64) -> Result<()> {
        m.run_to(version, &self.pool).await.classify()
    }

    async fn probe(&self) -> Status {
        let probe = sqlx::query("SELECT 1").execute(&self.pool);
        match tokio::time::timeout(READY_TIMEOUT, probe).await {
            Ok(Ok(_)) => Status::Up,
            Ok(Err(e)) => Status::Down(format!("sqlite: {}", kind_name(&classify(e))).into()),
            Err(_) => Status::Down("sqlite: timeout".into()),
        }
    }
}

impl HealthCheck for SqliteStore {
    fn name(&self) -> &'static str {
        "sqlite"
    }

    async fn check(&self) -> Status {
        let span = tracing::info_span!(
            "db.ready_check",
            db.system = "sqlite",
            db.operation = "SELECT",
            otel.status_code = tracing::field::Empty
        );
        let status = self.probe().instrument(span.clone()).await;
        span.record(
            "otel.status_code",
            if matches!(status, Status::Up) {
                "OK"
            } else {
                "ERROR"
            },
        );
        status
    }
}

impl fmt::Debug for SqliteStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SqliteStore")
            .field("location", &self.location)
            .finish_non_exhaustive()
    }
}
