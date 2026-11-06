//! [`PgStoreBuilder`]: runtime knobs on top of `DatabaseConfig`.

use std::fmt;
use std::time::Duration;

use mbr_config::types::DatabaseConfig;
use mbr_store_core::Result;
use sqlx::migrate::Migrator;

use crate::PgStore;

/// Default page size handed to `Limit::clamp` by `PgStore::limits`.
pub const DEFAULT_LIMIT: u32 = 50;
/// Default upper bound for a requested page size.
pub const DEFAULT_MAX_LIMIT: u32 = 1000;
/// Default budget for the readiness probe.
pub const DEFAULT_READY_TIMEOUT: Duration = Duration::from_secs(2);

/// Builds a [`PgStore`]. Obtain one with [`PgStore::builder`].
pub struct PgStoreBuilder {
    pub(crate) cfg: DatabaseConfig,
    pub(crate) danger_plaintext: bool,
    pub(crate) ready_timeout: Duration,
    pub(crate) default_limit: u32,
    pub(crate) max_limit: u32,
    pub(crate) migrator: Option<&'static Migrator>,
}

impl PgStoreBuilder {
    pub(crate) const fn new(cfg: DatabaseConfig) -> Self {
        Self {
            cfg,
            danger_plaintext: false,
            ready_timeout: DEFAULT_READY_TIMEOUT,
            default_limit: DEFAULT_LIMIT,
            max_limit: DEFAULT_MAX_LIMIT,
            migrator: None,
        }
    }

    /// Allow `sslmode=disable|allow|prefer` to a non-loopback host. Off by default; this is a
    /// runtime decision, never a cargo feature.
    #[must_use]
    pub const fn danger_plaintext(mut self, yes: bool) -> Self {
        self.danger_plaintext = yes;
        self
    }

    /// Budget for the `HealthCheck` probe (default 2 s).
    #[must_use]
    pub const fn ready_timeout(mut self, d: Duration) -> Self {
        self.ready_timeout = d;
        self
    }

    /// Page size used when a request names none (default 50).
    #[must_use]
    pub const fn default_limit(mut self, n: u32) -> Self {
        self.default_limit = n;
        self
    }

    /// Largest page size a request may ask for (default 1000).
    #[must_use]
    pub const fn max_limit(mut self, n: u32) -> Self {
        self.max_limit = n;
        self
    }

    /// Run these migrations during `connect`, on a standalone owner connection, before the pool
    /// is opened. Also remembered for a later `PgStore::migrate`.
    #[must_use]
    pub const fn migrator(mut self, m: &'static Migrator) -> Self {
        self.migrator = Some(m);
        self
    }

    /// Validate, migrate (if a migrator was given), open the pool and prove one connection works.
    ///
    /// # Errors
    /// `Config` for a bad `app_role`, a plaintext downgrade, an unparsable URL or a failing
    /// `SET ROLE`; `MigrationDrift` for a changed migration; `Unavailable` when the server cannot
    /// be reached.
    pub async fn connect(self) -> Result<PgStore> {
        PgStore::from_builder(self).await
    }
}

impl fmt::Debug for PgStoreBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PgStoreBuilder")
            .field("app_role", &self.cfg.app_role)
            .field("max_connections", &self.cfg.max_connections)
            .field("danger_plaintext", &self.danger_plaintext)
            .field("ready_timeout", &self.ready_timeout)
            .field("max_limit", &self.max_limit)
            .field("migrator", &self.migrator.map(|m| m.migrations.len()))
            .finish_non_exhaustive()
    }
}
