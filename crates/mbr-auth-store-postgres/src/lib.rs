//! PostgreSQL store for `mbr-auth-core`.
//!
//! Sessions, users, challenges, passkeys and recovery codes behind `sqlx`, with embedded
//! migrations. See `specs/006-auth/data-model.md` §11. Any number of replicas may share one
//! database: the session insert reads the user's authorization epoch `FOR UPDATE`, challenge
//! take is a single `DELETE … RETURNING`, recovery-code consume a conditional `UPDATE`.

#![forbid(unsafe_code)]

mod challenge;
mod error;
mod health;
mod invitations;
mod passkeys;
mod recovery;
#[cfg(feature = "server")]
mod server;
mod session;
#[cfg(feature = "integration")]
pub mod testing;
mod time;
mod users;

use std::fmt::{self, Write as _};

use mbr_config::types::DatabaseConfig;
use secrecy::ExposeSecret as _;
use sqlx::Connection as _;
use sqlx::migrate::{MigrateError, Migrator};
use sqlx::postgres::{PgConnection, PgPool, PgPoolOptions};

pub use error::ConnectError;
#[cfg(feature = "server")]
pub use server::{PgGrantStore, SERVER_MIGRATIONS_TABLE};

/// The embedded migrations.
pub static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// The fathom keel compatibility migration.
///
/// `migrations/compat/fathom_keel_to_mbr.sql` copies keel's `users` and `sessions` rows onto the
/// shared tables. Not embedded in [`MIGRATOR`]; applied by
/// [`PgAuthStore::migrate_from_fathom_keel`] or by hand.
pub const FATHOM_KEEL_COMPAT_SQL: &str =
    include_str!("../migrations/compat/fathom_keel_to_mbr.sql");

/// Every `mbr-auth-core` store port over one Postgres pool. `Clone` shares the pool.
#[derive(Clone)]
pub struct PgAuthStore {
    pool: PgPool,
}

impl fmt::Debug for PgAuthStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PgAuthStore")
            .field("pool", &self.pool)
            .finish()
    }
}

impl PgAuthStore {
    /// Open a pool from `cfg` and run the embedded migrations.
    ///
    /// Migrations run over `cfg.owner_url` when it is set (a role with DDL rights), otherwise
    /// over the pool. Every pooled connection runs `SET ROLE cfg.app_role` and
    /// `SET statement_timeout` when those are configured.
    ///
    /// # Errors
    /// The URL does not parse, the server is unreachable, or a migration fails.
    pub async fn connect(cfg: &DatabaseConfig) -> Result<Self, ConnectError> {
        let store = Self::connect_skip_migrations(cfg).await?;
        match &cfg.owner_url {
            Some(owner) => {
                let mut conn = PgConnection::connect(owner.expose_secret()).await?;
                MIGRATOR.run(&mut conn).await?;
                conn.close().await?;
            }
            None => store.migrate().await?,
        }
        Ok(store)
    }

    /// [`Self::connect`] without running migrations; call [`Self::migrate`] yourself.
    ///
    /// # Errors
    /// The URL does not parse or the server is unreachable.
    pub async fn connect_skip_migrations(cfg: &DatabaseConfig) -> Result<Self, ConnectError> {
        let role = cfg.app_role.clone();
        let statement_timeout = cfg.statement_timeout;
        let pool = PgPoolOptions::new()
            .max_connections(cfg.max_connections)
            .min_connections(cfg.min_connections)
            .acquire_timeout(cfg.acquire_timeout)
            .idle_timeout(cfg.idle_timeout)
            .after_connect(move |conn, _meta| {
                let role = role.clone();
                Box::pin(async move {
                    if let Some(role) = role {
                        // Identifier quoting: the role comes from the deployment's own config.
                        let sql = format!("SET ROLE \"{}\"", role.replace('"', "\"\""));
                        sqlx::query(sqlx::AssertSqlSafe(sql))
                            .execute(&mut *conn)
                            .await?;
                    }
                    if let Some(timeout) = statement_timeout {
                        let sql = format!("SET statement_timeout = {}", timeout.as_millis());
                        sqlx::query(sqlx::AssertSqlSafe(sql))
                            .execute(&mut *conn)
                            .await?;
                    }
                    Ok(())
                })
            })
            .connect(cfg.url.expose_secret())
            .await?;
        Ok(Self::from_pool(pool))
    }

    /// Wrap an existing pool. Nothing is migrated.
    #[must_use]
    pub const fn from_pool(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Run the embedded migrations over the pool (idempotent).
    ///
    /// # Errors
    /// A migration fails or the `_sqlx_migrations` history disagrees with the embedded set.
    pub async fn migrate(&self) -> Result<(), MigrateError> {
        MIGRATOR.run(&self.pool).await
    }

    /// Copy fathom keel's `users` and `sessions` onto the shared tables so pre-migration cookies
    /// keep resolving ([`FATHOM_KEEL_COMPAT_SQL`]). Idempotent; run after [`Self::migrate`].
    ///
    /// Opt in once during the keel cut-over:
    /// `PgAuthStore::connect(&cfg).await?.migrate_from_fathom_keel().await?`.
    ///
    /// # Errors
    /// keel's tables are absent or the pool's role cannot read them or write `auth_*`.
    pub async fn migrate_from_fathom_keel(&self) -> Result<(), sqlx::Error> {
        sqlx::raw_sql(FATHOM_KEEL_COMPAT_SQL)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// The underlying pool.
    #[must_use]
    pub const fn pool(&self) -> &PgPool {
        &self.pool
    }

    /// Every row of every table rendered as JSON text, for tests (never log this).
    pub async fn debug_dump(&self) -> String {
        const TABLES: [&str; 7] = [
            "auth_sessions",
            "auth_users",
            "auth_user_epochs",
            "auth_challenges",
            "auth_passkeys",
            "auth_recovery_codes",
            "auth_invitations",
        ];
        let mut out = String::new();
        for table in TABLES {
            // Table names come from the constant list above, never from input.
            let sql =
                format!("SELECT coalesce(json_agg(row_to_json(t))::text, '[]') FROM {table} t");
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
