//! [`PgStore`]: a hardened `PgPool` plus migrations and a readiness check.

use std::fmt;
use std::time::Duration;

use futures::future::BoxFuture;
use mbr_config::types::DatabaseConfig;
use mbr_health::{HealthCheck, Status};
use mbr_store_core::{Result, StoreError};
use secrecy::ExposeSecret as _;
use sqlx::migrate::Migrator;
use sqlx::postgres::{PgConnectOptions, PgConnection, PgPool, PgPoolOptions};
use sqlx::{Connection as _, Postgres, Transaction};
use tracing::{Instrument as _, warn};

use crate::options::PgStoreBuilder;
use crate::{ResultExt as _, classify, kind_name, tls};

/// SQLSTATEs a failing `set_config('role', …)` raises: `undefined_object`, `invalid_parameter_value`.
const SET_ROLE_SQLSTATES: [&str; 2] = ["42704", "22023"];

/// Serving pool for one Postgres database. Cheap to clone (`PgPool` is an `Arc`).
#[derive(Clone)]
pub struct PgStore {
    pool: PgPool,
    pub(crate) app_opts: PgConnectOptions,
    pub(crate) owner_opts: PgConnectOptions,
    pub(crate) app_role: Option<String>,
    pub(crate) statement_timeout: Option<Duration>,
    max_connections: u32,
    ready_timeout: Duration,
    default_limit: u32,
    max_limit: u32,
    migrator: Option<&'static Migrator>,
}

impl PgStore {
    /// Start configuring a store.
    #[must_use]
    pub const fn builder(cfg: DatabaseConfig) -> PgStoreBuilder {
        PgStoreBuilder::new(cfg)
    }

    /// `builder(cfg).connect()` with every default.
    ///
    /// # Errors
    /// See [`PgStoreBuilder::connect`].
    pub async fn connect(cfg: DatabaseConfig) -> Result<Self> {
        Self::builder(cfg).connect().await
    }

    pub(crate) async fn from_builder(b: PgStoreBuilder) -> Result<Self> {
        let cfg = b.cfg;
        if cfg.app_role.as_deref().is_some_and(|r| !valid_role(r)) {
            return Err(StoreError::Config("invalid app_role".into()));
        }
        let app_opts = tls::harden(cfg.url.expose_secret(), b.danger_plaintext)?;
        let owner_opts = if let Some(owner) = cfg.owner_url.as_ref() {
            tls::harden(owner.expose_secret(), b.danger_plaintext)?
        } else {
            if b.migrator.is_some() {
                warn!("database.owner_url unset; migrations will run as the serving user");
            }
            app_opts.clone()
        };
        if let Some(m) = b.migrator {
            run_migrator(&owner_opts, m, None).await?;
        }
        let role = cfg.app_role.clone();
        let statement_timeout = cfg.statement_timeout;
        // The pool retries a failing `after_connect` until `acquire_timeout` and reports only
        // `PoolTimedOut`, so prove the session setup on one standalone connection first: a bad
        // role surfaces here as `Config("SET ROLE <role> failed: <sqlstate>")`.
        {
            let mut probe = PgConnection::connect_with(&app_opts)
                .await
                .map_err(|e| connect_error(e, role.as_deref()))?;
            let outcome = session_setup(&mut probe, role.clone(), statement_timeout, None)
                .await
                .map_err(|e| connect_error(e, role.as_deref()));
            drop(probe.close().await);
            outcome?;
        }
        let pool = PgPoolOptions::new()
            .max_connections(cfg.max_connections)
            .min_connections(cfg.min_connections)
            .acquire_timeout(cfg.acquire_timeout)
            .idle_timeout(cfg.idle_timeout)
            .test_before_acquire(true)
            .after_connect(move |conn, _meta| {
                let role = role.clone();
                Box::pin(session_setup(conn, role, statement_timeout, None))
            })
            .connect_with(app_opts.clone())
            .await
            .map_err(|e| connect_error(e, cfg.app_role.as_deref()))?;
        // Prove a connection (and its `after_connect`) works before anyone depends on the pool.
        pool.acquire()
            .await
            .map(drop)
            .map_err(|e| connect_error(e, cfg.app_role.as_deref()))?;
        Ok(Self {
            pool,
            app_opts,
            owner_opts,
            app_role: cfg.app_role,
            statement_timeout,
            max_connections: cfg.max_connections,
            ready_timeout: b.ready_timeout,
            default_limit: b.default_limit,
            max_limit: b.max_limit,
            migrator: b.migrator,
        })
    }

    /// The serving pool: every connection already ran `SET ROLE` / `statement_timeout`.
    #[must_use]
    pub const fn pool(&self) -> &PgPool {
        &self.pool
    }

    /// `(default, max)` page sizes for `Limit::clamp`.
    #[must_use]
    pub const fn limits(&self) -> (u32, u32) {
        (self.default_limit, self.max_limit)
    }

    /// Begin a transaction on the pool with classification applied.
    ///
    /// # Errors
    /// `Unavailable` when no connection could be acquired in time.
    pub async fn begin(&self) -> Result<Transaction<'static, Postgres>> {
        self.pool.begin().await.classify()
    }

    /// Run the builder's migrator (idempotent). A no-op `Ok(())` when none was configured.
    ///
    /// # Errors
    /// `MigrationDrift` when an applied migration's checksum changed; the first failing
    /// statement otherwise, classified.
    pub async fn migrate(&self) -> Result<()> {
        match self.migrator {
            Some(m) => self.migrate_with(m).await,
            None => Ok(()),
        }
    }

    /// Run `m` on a standalone owner connection, never through the pool.
    ///
    /// # Errors
    /// As [`Self::migrate`].
    pub async fn migrate_with(&self, m: &Migrator) -> Result<()> {
        run_migrator(&self.owner_opts, m, None).await
    }

    /// Apply the builder's migrations up to and including `version`. Meant for tests that need
    /// an intermediate schema.
    ///
    /// # Errors
    /// As [`Self::migrate`], plus `Other` when `version` is not in the migrator.
    pub async fn migrate_to(&self, version: i64) -> Result<()> {
        let Some(m) = self.migrator else {
            return Err(StoreError::Config("no migrator configured".into()));
        };
        run_migrator(&self.owner_opts, m, Some(version)).await
    }

    /// Readiness probe within `ready_timeout`.
    async fn probe(&self) -> Status {
        let probe = sqlx::query("SELECT 1").execute(&self.pool);
        match tokio::time::timeout(self.ready_timeout, probe).await {
            Ok(Ok(_)) => Status::Up,
            Ok(Err(e)) => Status::Down(format!("postgres: {}", kind_name(&classify(e))).into()),
            Err(_) => Status::Down("postgres: timeout".into()),
        }
    }
}

impl HealthCheck for PgStore {
    fn name(&self) -> &'static str {
        "postgres"
    }

    async fn check(&self) -> Status {
        let span = tracing::info_span!(
            "db.ready_check",
            db.system = "postgresql",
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

impl fmt::Debug for PgStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PgStore")
            .field("host", &self.app_opts.get_host())
            .field("database", &self.app_opts.get_database())
            .field("app_role", &self.app_role)
            .field("max_connections", &self.max_connections)
            .field("statement_timeout", &self.statement_timeout)
            .finish_non_exhaustive()
    }
}

/// `^[A-Za-z_][A-Za-z0-9_$]{0,62}$`
pub(crate) fn valid_role(role: &str) -> bool {
    let mut chars = role.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    role.len() <= 63
        && (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}

/// The per-connection session setup shared by the serving pool and `SchemaHarness`.
pub(crate) fn session_setup(
    conn: &mut PgConnection,
    role: Option<String>,
    statement_timeout: Option<Duration>,
    search_path: Option<String>,
) -> BoxFuture<'_, std::result::Result<(), sqlx::Error>> {
    Box::pin(async move {
        if let Some(role) = role {
            sqlx::query("SELECT set_config('role', $1, false)")
                .bind(role)
                .execute(&mut *conn)
                .await?;
        }
        if let Some(t) = statement_timeout {
            sqlx::query("SELECT set_config('statement_timeout', $1, false)")
                .bind(format!("{}ms", t.as_millis()))
                .execute(&mut *conn)
                .await?;
        }
        if let Some(path) = search_path {
            sqlx::query("SELECT set_config('search_path', $1, false)")
                .bind(path)
                .execute(&mut *conn)
                .await?;
        }
        Ok(())
    })
}

/// Connect-phase errors: a failing `SET ROLE` is a configuration problem, not an outage.
fn connect_error(e: sqlx::Error, role: Option<&str>) -> StoreError {
    if let sqlx::Error::Database(db) = &e
        && let Some(code) = db.code()
        && SET_ROLE_SQLSTATES.contains(&code.as_ref())
    {
        return StoreError::Config(format!(
            "SET ROLE {} failed: {code}",
            role.unwrap_or("<unset>")
        ));
    }
    classify(e)
}

/// Open one owner connection, run (part of) `m`, close it.
pub(crate) async fn run_migrator(
    opts: &PgConnectOptions,
    m: &Migrator,
    target: Option<i64>,
) -> Result<()> {
    let span = tracing::info_span!(
        "db.migrate",
        db.system = "postgresql",
        db.operation = "MIGRATE",
        migrations = m.migrations.len(),
        target = target
    );
    async {
        let mut conn = PgConnection::connect_with(opts).await.classify()?;
        let outcome = match target {
            Some(v) => m.run_to(v, &mut conn).await,
            None => m.run(&mut conn).await,
        }
        .classify();
        // Best effort: the server drops the session anyway if close fails.
        drop(conn.close().await);
        outcome
    }
    .instrument(span)
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn role_validation() {
        assert!(valid_role("app"));
        assert!(valid_role("_svc$1"));
        assert!(!valid_role(""));
        assert!(!valid_role("1app"));
        assert!(!valid_role("app;DROP"));
        assert!(!valid_role("app role"));
        assert!(!valid_role(&"a".repeat(64)));
        assert!(valid_role(&"a".repeat(63)));
    }
}
