//! A process-wide Postgres 17 container and one fresh database per test.
//!
//! Enabled by the `integration` feature; needs a Docker daemon.

use std::sync::atomic::{AtomicU32, Ordering};

use mbr_config::types::DatabaseConfig;
use secrecy::SecretString;
use sqlx::Connection as _;
use sqlx::postgres::PgConnection;
use testcontainers::runners::AsyncRunner as _;
use testcontainers::{ContainerAsync, ImageExt as _, TestcontainersError};
use testcontainers_modules::postgres::Postgres;
use tokio::sync::OnceCell;

use crate::{ConnectError, PgAuthStore};

const IMAGE_TAG: &str = "17-alpine";
const ADMIN_USER: &str = "postgres";
const ADMIN_PASSWORD: &str = "postgres";

// A `static` is never dropped, so this container outlives the test process. It carries the
// repo's test label and `scripts/clean-house.sh` (run by the Makefile test targets) removes it.
static CONTAINER: OnceCell<Server> = OnceCell::const_new();
static DATABASES: AtomicU32 = AtomicU32::new(0);

/// Why a test database could not be prepared.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum TestingError {
    /// Docker refused to start or describe the container.
    #[error("postgres container: {0}")]
    Container(#[from] TestcontainersError),
    /// `CREATE DATABASE` or the admin connection failed.
    #[error("postgres admin connection: {0}")]
    Sqlx(#[from] sqlx::Error),
    /// The store could not connect or migrate.
    #[error(transparent)]
    Connect(#[from] ConnectError),
}

/// The running container and how to reach it.
#[derive(Debug)]
pub struct Server {
    _container: ContainerAsync<Postgres>,
    host: String,
    port: u16,
}

impl Server {
    /// `postgres://postgres:postgres@host:port/<db>`.
    #[must_use]
    pub fn url(&self, db: &str) -> String {
        format!(
            "postgres://{ADMIN_USER}:{ADMIN_PASSWORD}@{}:{}/{db}",
            self.host, self.port
        )
    }
}

/// Start (once per process) and return the shared container.
///
/// # Errors
/// Docker is unavailable or the image could not be pulled or started.
pub async fn container() -> Result<&'static Server, TestingError> {
    CONTAINER
        .get_or_try_init(|| async {
            let container = Postgres::default()
                .with_tag(IMAGE_TAG)
                .with_label("org.mbround18.shared", "test")
                .start()
                .await?;
            let host = container.get_host().await?.to_string();
            let port = container.get_host_port_ipv4(5432).await?;
            Ok(Server {
                _container: container,
                host,
                port,
            })
        })
        .await
}

/// A `DatabaseConfig` pointing at a brand-new database on the shared container.
///
/// # Errors
/// The container is unavailable or `CREATE DATABASE` fails.
pub async fn fresh_config() -> Result<DatabaseConfig, TestingError> {
    let server = container().await?;
    let n = DATABASES.fetch_add(1, Ordering::Relaxed);
    let name = format!("auth_test_{n}");
    let mut admin = PgConnection::connect(&server.url("postgres")).await?;
    sqlx::query(sqlx::AssertSqlSafe(format!("CREATE DATABASE {name}")))
        .execute(&mut admin)
        .await?;
    admin.close().await?;
    let mut cfg = DatabaseConfig::new(SecretString::from(server.url(&name)));
    cfg.max_connections = 8;
    Ok(cfg)
}

/// A migrated store on a brand-new database.
///
/// # Errors
/// See [`fresh_config`] and [`PgAuthStore::connect`].
pub async fn fresh_store() -> Result<PgAuthStore, TestingError> {
    let cfg = fresh_config().await?;
    Ok(PgAuthStore::connect(&cfg).await?)
}

/// A migrated `PgGrantStore` on a brand-new database.
///
/// # Errors
/// See [`fresh_config`]; a connection or migration failure.
#[cfg(feature = "server")]
pub async fn fresh_grant_store() -> Result<crate::PgGrantStore, TestingError> {
    let cfg = fresh_config().await?;
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(cfg.max_connections)
        .connect(secrecy::ExposeSecret::expose_secret(&cfg.url))
        .await?;
    let store = crate::PgGrantStore::new(pool);
    store.migrate().await.map_err(ConnectError::from)?;
    Ok(store)
}
