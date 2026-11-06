//! Shared testcontainers helpers (feature `integration`).
//!
//! Each helper hands out an [`Arc`] to a running container. Tests that overlap share one server;
//! when the last `Arc` in the binary drops, `testcontainers` removes the container, so nothing is
//! left behind after `cargo test` (the Rust `testcontainers` has no exit-time reaper, and a
//! `static` would leak a container per run). Hold the `Arc` for the whole test, and call the
//! helper from inside the tokio runtime, since the drop talks to Docker.
//!
//! The URLs are loopback, which satisfies the adapters' TLS enforcement without
//! `danger_plaintext`, and are wrapped in [`SecretString`] so a failing assertion never prints a
//! password.

use std::sync::{Arc, Weak};
use std::time::Duration;

use secrecy::SecretString;
use testcontainers::core::{ContainerPort, WaitFor};
use testcontainers::runners::AsyncRunner as _;
use testcontainers::{ContainerAsync, GenericImage, ImageExt as _, TestcontainersError};
use testcontainers_modules::mongo::Mongo as MongoImage;
use testcontainers_modules::postgres::Postgres as PostgresImage;
use testcontainers_modules::redis::{REDIS_PORT, Redis as RedisImage};
use tokio::sync::Mutex;

const POSTGRES_TAG: &str = "16-alpine";
const MONGO_TAG: &str = "7";
const REDIS_TAG: &str = "7-alpine";
const PG_USER: &str = "postgres";
const PG_PASSWORD: &str = "postgres";
const PG_DATABASE: &str = "mbr_test";
/// The NOLOGIN role `mbr-store-postgres` switches to on every pooled connection.
pub const APP_ROLE: &str = "app";
/// The database the Mongo URI selects.
pub const MONGO_DATABASE: &str = "mbr_test";
/// The bucket name the S3 helper reserves; create it with `ensure_bucket(true)`.
pub const S3_BUCKET: &str = "mbr-test";
const S3_REGION: &str = "us-east-1";
const S3_ACCESS_KEY: &str = "mbrtestadmin";
const S3_SECRET_KEY: &str = "mbrtestadmin-secret";
const S3_IMAGE: (&str, &str) = ("rustfs/rustfs", "latest");
const S3_PORT: u16 = 9000;
/// How long [`minio`] waits for the S3 port to accept connections after the process starts.
const S3_LISTEN_TIMEOUT: Duration = Duration::from_secs(60);

/// Grants that make `app` a working application role on the test database.
const PG_INIT_SQL: &str = "\
CREATE ROLE app NOLOGIN;
GRANT CONNECT ON DATABASE mbr_test TO app;
GRANT USAGE, CREATE ON SCHEMA public TO app;
GRANT ALL PRIVILEGES ON ALL TABLES IN SCHEMA public TO app;
GRANT ALL PRIVILEGES ON ALL SEQUENCES IN SCHEMA public TO app;
ALTER DEFAULT PRIVILEGES FOR ROLE postgres IN SCHEMA public GRANT ALL PRIVILEGES ON TABLES TO app;
ALTER DEFAULT PRIVILEGES FOR ROLE postgres IN SCHEMA public GRANT ALL PRIVILEGES ON SEQUENCES TO app;
";

static POSTGRES: Mutex<Weak<Postgres>> = Mutex::const_new(Weak::new());
static MONGO: Mutex<Weak<Mongo>> = Mutex::const_new(Weak::new());
static REDIS: Mutex<Weak<Redis>> = Mutex::const_new(Weak::new());
static MINIO: Mutex<Weak<Minio>> = Mutex::const_new(Weak::new());

/// Reuse the live container if a test still holds it, else start one and remember it weakly.
///
/// The lock is held across `start` on purpose: two tests racing on an empty slot must not start
/// two containers.
#[allow(
    clippy::significant_drop_tightening,
    reason = "the guard must cover the container start to serialise it"
)]
async fn shared<T, F, Fut>(slot: &Mutex<Weak<T>>, start: F) -> Result<Arc<T>, ContainerError>
where
    T: Send + Sync,
    F: FnOnce() -> Fut + Send,
    Fut: Future<Output = Result<T, ContainerError>> + Send,
{
    let mut slot = slot.lock().await;
    if let Some(live) = slot.upgrade() {
        return Ok(live);
    }
    let fresh = Arc::new(start().await?);
    *slot = Arc::downgrade(&fresh);
    Ok(fresh)
}

/// A container could not be started or described.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ContainerError {
    /// Docker refused to pull, start or describe the container.
    #[error("{service} container: {source}")]
    Docker {
        /// Which helper failed: `postgres`, `mongo`, `redis` or `s3`.
        service: &'static str,
        /// The underlying `testcontainers` error.
        #[source]
        source: TestcontainersError,
    },
    /// The container started but never accepted connections on its published port.
    #[error("{service} container: port {port} not listening after {timeout:?}")]
    NotListening {
        /// Which helper failed.
        service: &'static str,
        /// Published host port that stayed closed.
        port: u16,
        /// How long the helper waited.
        timeout: Duration,
    },
}

fn fail(service: &'static str) -> impl FnOnce(TestcontainersError) -> ContainerError {
    move |source| ContainerError::Docker { service, source }
}

/// Poll a loopback TCP port until it accepts a connection.
async fn wait_listening(
    service: &'static str,
    host: &str,
    port: u16,
) -> Result<(), ContainerError> {
    let deadline = tokio::time::Instant::now() + S3_LISTEN_TIMEOUT;
    loop {
        if tokio::net::TcpStream::connect((host, port)).await.is_ok() {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(ContainerError::NotListening {
                service,
                port,
                timeout: S3_LISTEN_TIMEOUT,
            });
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// `RustFS` accepts TCP connections (and resets them, or answers 503) for a moment before the
/// S3 front end is up: poll `GET /` until any response below 500 arrives.
async fn wait_http_serving(
    service: &'static str,
    host: &str,
    port: u16,
) -> Result<(), ContainerError> {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let deadline = tokio::time::Instant::now() + S3_LISTEN_TIMEOUT;
    let request = format!("GET / HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\n\r\n");
    loop {
        let attempt = async {
            let mut stream = tokio::net::TcpStream::connect((host, port)).await.ok()?;
            stream.write_all(request.as_bytes()).await.ok()?;
            let mut buf = [0u8; 64];
            let n = stream.read(&mut buf).await.ok()?;
            // "HTTP/1.1 403 Forbidden" → the status is the three digits after the first space.
            let head = std::str::from_utf8(&buf[..n]).ok()?;
            let code: u16 = head.split(' ').nth(1)?.parse().ok()?;
            (code < 500).then_some(())
        };
        if tokio::time::timeout(Duration::from_secs(2), attempt)
            .await
            .ok()
            .flatten()
            .is_some()
        {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(ContainerError::NotListening {
                service,
                port,
                timeout: S3_LISTEN_TIMEOUT,
            });
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

/// A running PostgreSQL 16 with database `mbr_test` and a NOLOGIN role `app`.
///
/// `url` and `owner_url` both log in as the superuser `postgres`; the adapter's `after_connect`
/// switches pooled connections to [`APP_ROLE`], while migrations use `owner_url` directly.
pub struct Postgres {
    _container: ContainerAsync<PostgresImage>,
    /// `postgres://…/mbr_test` for the serving pool.
    pub url: SecretString,
    /// Same server, for migrations and admin statements.
    pub owner_url: SecretString,
    /// [`APP_ROLE`].
    pub app_role: String,
    /// Loopback host the container is published on.
    pub host: String,
    /// Published port for 5432.
    pub port: u16,
}

/// Start, or share while another test holds it, the PostgreSQL container.
///
/// # Errors
/// Docker is unavailable or the image could not be pulled or started.
pub async fn postgres() -> Result<Arc<Postgres>, ContainerError> {
    shared(&POSTGRES, || async {
        let image = PostgresImage::default()
            .with_db_name(PG_DATABASE)
            .with_user(PG_USER)
            .with_password(PG_PASSWORD)
            .with_init_sql(PG_INIT_SQL.as_bytes().to_vec())
            .with_tag(POSTGRES_TAG)
            .with_label("org.mbround18.shared", "test");
        let container = image.start().await.map_err(fail("postgres"))?;
        let host = container
            .get_host()
            .await
            .map_err(fail("postgres"))?
            .to_string();
        let port = container
            .get_host_port_ipv4(5432)
            .await
            .map_err(fail("postgres"))?;
        let url = format!("postgres://{PG_USER}:{PG_PASSWORD}@{host}:{port}/{PG_DATABASE}");
        Ok(Postgres {
            _container: container,
            url: SecretString::from(url.clone()),
            owner_url: SecretString::from(url),
            app_role: APP_ROLE.to_owned(),
            host,
            port,
        })
    })
    .await
}

/// A running MongoDB 7 standalone; the URI selects [`MONGO_DATABASE`].
pub struct Mongo {
    _container: ContainerAsync<MongoImage>,
    /// `mongodb://127.0.0.1:<port>/mbr_test`.
    pub uri: SecretString,
    /// [`MONGO_DATABASE`].
    pub database: String,
    /// Loopback host the container is published on.
    pub host: String,
    /// Published port for 27017.
    pub port: u16,
}

/// Start, or share while another test holds it, the MongoDB container.
///
/// # Errors
/// Docker is unavailable or the image could not be pulled or started.
pub async fn mongo() -> Result<Arc<Mongo>, ContainerError> {
    shared(&MONGO, || async {
        let container = MongoImage::default()
            .with_tag(MONGO_TAG)
            .with_label("org.mbround18.shared", "test")
            .start()
            .await
            .map_err(fail("mongo"))?;
        let host = container
            .get_host()
            .await
            .map_err(fail("mongo"))?
            .to_string();
        let port = container
            .get_host_port_ipv4(27017)
            .await
            .map_err(fail("mongo"))?;
        Ok(Mongo {
            _container: container,
            uri: SecretString::from(format!("mongodb://{host}:{port}/{MONGO_DATABASE}")),
            database: MONGO_DATABASE.to_owned(),
            host,
            port,
        })
    })
    .await
}

/// A running Redis 7 without authentication.
pub struct Redis {
    _container: ContainerAsync<RedisImage>,
    /// `redis://127.0.0.1:<port>`.
    pub url: SecretString,
    /// Loopback host the container is published on.
    pub host: String,
    /// Published port for 6379.
    pub port: u16,
}

/// Start, or share while another test holds it, the Redis container.
///
/// # Errors
/// Docker is unavailable or the image could not be pulled or started.
pub async fn redis() -> Result<Arc<Redis>, ContainerError> {
    shared(&REDIS, || async {
        let container = RedisImage::default()
            .with_tag(REDIS_TAG)
            .with_label("org.mbround18.shared", "test")
            .start()
            .await
            .map_err(fail("redis"))?;
        let host = container
            .get_host()
            .await
            .map_err(fail("redis"))?
            .to_string();
        let port = container
            .get_host_port_ipv4(REDIS_PORT)
            .await
            .map_err(fail("redis"))?;
        Ok(Redis {
            _container: container,
            url: SecretString::from(format!("redis://{host}:{port}")),
            host,
            port,
        })
    })
    .await
}

/// A running S3-compatible server with static credentials.
///
/// The image is [RustFS](https://rustfs.com) (`rustfs/rustfs`): `MinIO`'s public images stopped
/// being pullable in 2026, and `RustFS` speaks the same S3 API with the same path-style endpoint.
/// The bucket [`S3_BUCKET`] is **not** created here; call the adapter's `ensure_bucket(true)`.
pub struct Minio {
    _container: ContainerAsync<GenericImage>,
    /// `http://127.0.0.1:<port>`, path-style.
    pub endpoint: String,
    /// Region the server accepts (`us-east-1`).
    pub region: String,
    /// Root access key.
    pub access_key: String,
    /// Root secret key.
    pub secret_key: SecretString,
    /// [`S3_BUCKET`].
    pub bucket: String,
}

/// Start, or share while another test holds it, the S3-compatible container.
///
/// # Errors
/// Docker is unavailable or the image could not be pulled or started.
pub async fn minio() -> Result<Arc<Minio>, ContainerError> {
    shared(&MINIO, || async {
        // RustFS writes its logs to a directory, not stdout, so the only log line is the
        // launcher's; the port is then polled until it accepts connections.
        let container = GenericImage::new(S3_IMAGE.0, S3_IMAGE.1)
            .with_exposed_port(ContainerPort::Tcp(S3_PORT))
            .with_wait_for(WaitFor::message_on_stdout("Starting: /usr/bin/rustfs"))
            .with_env_var("RUSTFS_ADDRESS", format!(":{S3_PORT}"))
            .with_env_var("RUSTFS_ACCESS_KEY", S3_ACCESS_KEY)
            .with_env_var("RUSTFS_SECRET_KEY", S3_SECRET_KEY)
            .with_cmd(["/data"])
            .with_label("org.mbround18.shared", "test")
            .start()
            .await
            .map_err(fail("s3"))?;
        let host = container.get_host().await.map_err(fail("s3"))?.to_string();
        let port = container
            .get_host_port_ipv4(S3_PORT)
            .await
            .map_err(fail("s3"))?;
        wait_listening("s3", &host, port).await?;
        wait_http_serving("s3", &host, port).await?;
        Ok(Minio {
            _container: container,
            endpoint: format!("http://{host}:{port}"),
            region: S3_REGION.to_owned(),
            access_key: S3_ACCESS_KEY.to_owned(),
            secret_key: SecretString::from(S3_SECRET_KEY),
            bucket: S3_BUCKET.to_owned(),
        })
    })
    .await
}

impl std::fmt::Debug for Postgres {
    /// Omits the container (whose env vars hold the credentials) and every secret.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Postgres")
            .field("app_role", &self.app_role)
            .field("host", &self.host)
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for Mongo {
    /// Omits the container (whose env vars hold the credentials) and every secret.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mongo")
            .field("database", &self.database)
            .field("host", &self.host)
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for Redis {
    /// Omits the container (whose env vars hold the credentials) and every secret.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Redis")
            .field("host", &self.host)
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for Minio {
    /// Omits the container (whose env vars hold the credentials) and every secret.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Minio")
            .field("endpoint", &self.endpoint)
            .field("region", &self.region)
            .field("bucket", &self.bucket)
            .finish_non_exhaustive()
    }
}
