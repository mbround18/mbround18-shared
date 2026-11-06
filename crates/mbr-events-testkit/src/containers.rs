//! A `JetStream`-enabled NATS testcontainer (feature `integration`).
//!
//! [`nats`] shares one plaintext server among the tests that overlap in a binary; when the last
//! `Arc` drops, `testcontainers` removes the container. [`with_auth`] starts a private server
//! with one credential family enabled so auth-variant tests do not disturb the shared one.
//! Call these from inside the tokio runtime: the drop talks to Docker.

use std::sync::{Arc, Weak};
use std::time::Duration;

use mbr_events_nats::{CredentialSpec, NatsConfig};
use testcontainers::core::{ContainerPort, WaitFor};
use testcontainers::runners::AsyncRunner as _;
use testcontainers::{ContainerAsync, GenericImage, ImageExt as _, TestcontainersError};
use tokio::sync::Mutex;

/// Default image; override with `MBR_TEST_NATS_IMAGE` (`name:tag`).
pub const DEFAULT_IMAGE: &str = "nats:2.12-alpine";
/// `MBR_TEST_NATS_IMAGE`.
pub const IMAGE_ENV: &str = "MBR_TEST_NATS_IMAGE";
const NATS_PORT: u16 = 4222;
const READY: &str = "Server is ready";
const STARTUP_TIMEOUT: Duration = Duration::from_secs(60);
const TEST_TOKEN: &str = "mbr-test-token";
const TEST_USER: &str = "mbr";
const TEST_PASSWORD: &str = "mbr-test-password";
const CONF_PATH: &str = "/etc/nats/mbr-test.conf";

static SHARED: Mutex<Weak<NatsContainer>> = Mutex::const_new(Weak::new());

/// Which credential family the server requires.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CredentialKind {
    /// No authentication.
    None,
    /// `--auth <token>`.
    Token,
    /// `--user`/`--pass`.
    UserPass,
    /// An `authorization { users = [{ nkey }] }` block; the seed is generated per container.
    NKey,
}

/// A container could not be started or controlled.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ContainerError {
    /// Docker refused to pull, start, stop or describe the container.
    #[error("nats container: {0}")]
    Docker(#[from] TestcontainersError),
}

/// A running NATS server with `JetStream` on.
pub struct NatsContainer {
    container: ContainerAsync<GenericImage>,
    host: String,
    port: u16,
    kind: CredentialKind,
    credentials: CredentialSpec,
}

impl NatsContainer {
    /// `nats://host:port`.
    #[must_use]
    pub fn url(&self) -> String {
        format!("nats://{}:{}", self.host, self.port)
    }

    /// Which credential family this server requires.
    #[must_use]
    pub const fn kind(&self) -> CredentialKind {
        self.kind
    }

    /// The credentials that satisfy this server.
    #[must_use]
    pub const fn credentials(&self) -> &CredentialSpec {
        &self.credentials
    }

    /// A config that connects to this server: plaintext, short timeouts, no inline fallback.
    #[must_use]
    pub fn config(&self) -> NatsConfig {
        let mut cfg = NatsConfig::new([self.url()])
            .with_credentials(self.credentials.clone())
            .with_name("mbr-events-testkit")
            .danger_plaintext();
        cfg.connect_timeout = Duration::from_secs(10);
        cfg.request_timeout = Duration::from_secs(5);
        cfg.drain_timeout = Duration::from_secs(2);
        cfg.allow_inline_fallback = false;
        cfg
    }

    /// Stop the server process (connections drop; the published port stays reserved).
    ///
    /// # Errors
    /// Docker refused.
    pub async fn stop(&self) -> Result<(), ContainerError> {
        self.container.stop_with_timeout(Some(2)).await?;
        Ok(())
    }

    /// Start a stopped server again on the same port.
    ///
    /// # Errors
    /// Docker refused.
    pub async fn start(&self) -> Result<(), ContainerError> {
        self.container.start().await?;
        Ok(())
    }
}

impl std::fmt::Debug for NatsContainer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NatsContainer")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

/// Start, or share while another test holds it, the unauthenticated server.
///
/// # Errors
/// Docker is unavailable or the image could not be pulled or started.
#[allow(
    clippy::significant_drop_tightening,
    reason = "the guard must cover the container start to serialise it"
)]
pub async fn nats() -> Result<Arc<NatsContainer>, ContainerError> {
    let mut slot = SHARED.lock().await;
    if let Some(live) = slot.upgrade() {
        return Ok(live);
    }
    let fresh = Arc::new(with_auth(CredentialKind::None).await?);
    *slot = Arc::downgrade(&fresh);
    Ok(fresh)
}

/// Start a private server requiring `kind`.
///
/// # Errors
/// Docker is unavailable or the image could not be pulled or started.
pub async fn with_auth(kind: CredentialKind) -> Result<NatsContainer, ContainerError> {
    start(kind, None).await
}

/// Start a private unauthenticated server on a fixed published port.
///
/// Docker reassigns a random published port on restart, so a server that must keep its address
/// across [`NatsContainer::stop`] / [`NatsContainer::start`] needs the port pinned.
///
/// # Errors
/// Docker is unavailable, no free local port could be reserved, or the image could not be
/// pulled or started.
pub async fn restartable() -> Result<NatsContainer, ContainerError> {
    let port = free_port()?;
    start(CredentialKind::None, Some(port)).await
}

/// Reserve-and-release a local TCP port. Racy by nature, but good enough for a test box.
fn free_port() -> Result<u16, ContainerError> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0")
        .map_err(|e| ContainerError::Docker(TestcontainersError::other(e)))?;
    let port = listener
        .local_addr()
        .map_err(|e| ContainerError::Docker(TestcontainersError::other(e)))?
        .port();
    drop(listener);
    Ok(port)
}

async fn start(
    kind: CredentialKind,
    host_port: Option<u16>,
) -> Result<NatsContainer, ContainerError> {
    let (name, tag) = image();
    let mut request = GenericImage::new(name, tag)
        .with_exposed_port(ContainerPort::Tcp(NATS_PORT))
        .with_wait_for(WaitFor::message_on_stderr(READY))
        .with_startup_timeout(STARTUP_TIMEOUT);
    if let Some(p) = host_port {
        request = request.with_mapped_port(p, ContainerPort::Tcp(NATS_PORT));
    }
    let mut cmd: Vec<String> = ["-js", "-sd", "/data"].map(str::to_owned).into();
    let credentials = match kind {
        CredentialKind::None => CredentialSpec::None,
        CredentialKind::Token => {
            cmd.extend(["--auth".to_owned(), TEST_TOKEN.to_owned()]);
            CredentialSpec::token(TEST_TOKEN)
        }
        CredentialKind::UserPass => {
            cmd.extend([
                "--user".to_owned(),
                TEST_USER.to_owned(),
                "--pass".to_owned(),
                TEST_PASSWORD.to_owned(),
            ]);
            CredentialSpec::user_pass(TEST_USER, TEST_PASSWORD)
        }
        CredentialKind::NKey => {
            let pair = nkeys::KeyPair::new_user();
            let conf = format!(
                "authorization {{\n  users = [\n    {{ nkey: \"{}\" }}\n  ]\n}}\n",
                pair.public_key()
            );
            request = request.with_copy_to(CONF_PATH, conf.into_bytes());
            cmd.extend(["-c".to_owned(), CONF_PATH.to_owned()]);
            CredentialSpec::nkey(pair.seed().map_err(|_| {
                ContainerError::Docker(TestcontainersError::other("nkey seed unavailable"))
            })?)
        }
    };
    let container = request.with_cmd(cmd).start().await?;
    let host = container.get_host().await?.to_string();
    let port = container.get_host_port_ipv4(NATS_PORT).await?;
    Ok(NatsContainer {
        container,
        host,
        port,
        kind,
        credentials,
    })
}

fn image() -> (String, String) {
    let spec = std::env::var(IMAGE_ENV).unwrap_or_else(|_| DEFAULT_IMAGE.to_owned());
    match spec.rsplit_once(':') {
        Some((name, tag)) if !name.contains('/') || !tag.contains('/') => {
            (name.to_owned(), tag.to_owned())
        }
        _ => (spec, "latest".to_owned()),
    }
}
