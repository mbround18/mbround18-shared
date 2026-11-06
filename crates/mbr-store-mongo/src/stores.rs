//! [`MongoStores`]: one `Client` per process, a pinned database, index reconciliation and a
//! readiness check.

use std::fmt;
use std::time::Duration;

use mbr_health::{HealthCheck, Status};
use mbr_store_core::{Result, StoreError};
use mongodb::bson::{Document, doc};
use mongodb::options::ClientOptions;
use mongodb::{Client, Collection, Database};
use secrecy::ExposeSecret as _;
use tracing::Instrument as _;

use crate::{IndexSpec, MongoConfig, ResultExt as _, classify};

/// Bound on the readiness `ping`.
pub const READY_TIMEOUT: Duration = Duration::from_secs(2);

/// A connected MongoDB client pinned to the database the URI names. Cheap to clone.
#[derive(Clone)]
pub struct MongoStores {
    client: Client,
    db: Database,
    host: String,
    server_selection_timeout: Duration,
}

impl MongoStores {
    /// Validate `cfg`, build the client and prove it with one `ping`.
    ///
    /// # Errors
    /// - `Config` from [`MongoConfig::check`], the driver's URI validation or authentication;
    /// - `Unavailable` when no server answers within `server_selection_timeout`
    ///   (`"mongodb: timeout"` when even the driver did not give up in time).
    pub async fn connect(cfg: MongoConfig) -> Result<Self> {
        let v = cfg.validated()?;
        let span = tracing::info_span!(
            "db.connect",
            db.system = "mongodb",
            server.address = %v.host,
            db.namespace = %v.database
        );
        async {
            let mut opts = ClientOptions::parse(cfg.uri.expose_secret())
                .await
                .map_err(connect_error)?;
            opts.server_selection_timeout = Some(cfg.server_selection_timeout);
            opts.connect_timeout = Some(cfg.server_selection_timeout);
            if opts.app_name.is_none() {
                opts.app_name = Some("mbr-store-mongo".to_owned());
            }
            let client = Client::with_options(opts).map_err(connect_error)?;
            let db = client.database(&v.database);
            let this = Self {
                client,
                db,
                host: v.host,
                server_selection_timeout: cfg.server_selection_timeout,
            };
            this.ping(cfg.server_selection_timeout + Duration::from_secs(1))
                .await?;
            Ok(this)
        }
        .instrument(span)
        .await
    }

    /// The process-wide client, for callers that need sessions or other databases.
    #[must_use]
    pub const fn client(&self) -> &Client {
        &self.client
    }

    /// The database the URI named.
    #[must_use]
    pub const fn database(&self) -> &Database {
        &self.db
    }

    /// Typed handle on `name` in [`Self::database`].
    #[must_use]
    pub fn collection<T: Send + Sync>(&self, name: &str) -> Collection<T> {
        self.db.collection(name)
    }

    /// The server-selection timeout in force.
    #[must_use]
    pub const fn server_selection_timeout(&self) -> Duration {
        self.server_selection_timeout
    }

    /// Create every index that does not exist yet; identical re-runs are no-ops.
    ///
    /// # Errors
    /// `Config` when a spec's name already exists with a different definition; transport
    /// errors classified.
    pub async fn ensure_indexes(&self, specs: &[IndexSpec]) -> Result<()> {
        let span = tracing::info_span!(
            "db.ensure_indexes",
            db.system = "mongodb",
            db.operation = "createIndexes",
            indexes = specs.len()
        );
        async {
            for spec in specs {
                self.db
                    .collection::<Document>(&spec.collection)
                    .create_index(spec.model())
                    .await
                    .classify()?;
            }
            Ok(())
        }
        .instrument(span)
        .await
    }

    /// `ping` within `timeout`.
    async fn ping(&self, timeout: Duration) -> Result<()> {
        let fut = self.db.run_command(doc! { "ping": 1 });
        tokio::time::timeout(timeout, fut).await.map_or_else(
            |_| Err(StoreError::Unavailable("mongodb: timeout".into())),
            |res| res.classify().map(drop),
        )
    }

    async fn probe(&self) -> Status {
        match self.ping(READY_TIMEOUT).await {
            Ok(()) => Status::Up,
            Err(StoreError::Unavailable(why)) => Status::Down(why),
            Err(e) => Status::Down(format!("mongodb: {}", e.code()).into()),
        }
    }
}

/// Connect-phase driver errors; the URI never reaches the message.
fn connect_error(e: mongodb::error::Error) -> StoreError {
    match classify(e) {
        StoreError::Other(_) => StoreError::Config("invalid MongoDB client options".into()),
        other => other,
    }
}

impl HealthCheck for MongoStores {
    fn name(&self) -> &'static str {
        "mongodb"
    }

    async fn check(&self) -> Status {
        let span = tracing::info_span!(
            "db.ready_check",
            db.system = "mongodb",
            db.operation = "ping",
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

impl fmt::Debug for MongoStores {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MongoStores")
            .field("host", &self.host)
            .field("database", &self.db.name())
            .field("server_selection_timeout", &self.server_selection_timeout)
            .finish_non_exhaustive()
    }
}
