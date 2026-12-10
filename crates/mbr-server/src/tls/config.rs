//! [`TlsAcceptorConfig`]: certificate, key and hardening knobs that build a rustls `ServerConfig`.

use std::fmt;
use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use ipnet::IpNet;
use mbr_config::{ConfigError, StartError};
use rustls::ServerConfig;
use rustls_pki_types::pem::{self, PemObject as _};
use rustls_pki_types::{CertificateDer, PrivateKeyDer};

/// Default time a client has to finish the TLS handshake (and PROXY header).
pub const DEFAULT_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// Default number of handshakes in flight at once; further connections queue.
pub const DEFAULT_MAX_CONCURRENT_HANDSHAKES: usize = 1024;

/// Why TLS could not be configured or bound.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum TlsError {
    /// The certificate file could not be read.
    #[error("cannot read TLS certificate {path}: {source}")]
    ReadCert {
        /// File that was requested.
        path: PathBuf,
        /// The OS error.
        #[source]
        source: io::Error,
    },
    /// The private key file could not be read.
    #[error("cannot read TLS private key {path}: {source}")]
    ReadKey {
        /// File that was requested.
        path: PathBuf,
        /// The OS error.
        #[source]
        source: io::Error,
    },
    /// A PEM document did not parse.
    #[error("cannot parse TLS {what}: {source}")]
    ParsePem {
        /// `"certificate"` or `"private key"`.
        what: &'static str,
        /// The parser's error.
        #[source]
        source: pem::Error,
    },
    /// The certificate PEM held no `CERTIFICATE` block.
    #[error("TLS certificate PEM contains no certificates")]
    NoCertificates,
    /// rustls rejected the certificate/key pair or the protocol settings.
    #[error("TLS configuration rejected: {source}")]
    Rustls {
        /// rustls' error.
        #[source]
        source: rustls::Error,
    },
    /// The listening socket could not be bound.
    #[error("cannot bind {addr}: {source}")]
    Bind {
        /// Address that was requested.
        addr: SocketAddr,
        /// The OS error.
        #[source]
        source: io::Error,
    },
}

impl TlsError {
    /// Stable `snake_case` code for logs and problem bodies.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::ReadCert { .. } => "tls_read_cert",
            Self::ReadKey { .. } => "tls_read_key",
            Self::ParsePem { .. } => "tls_parse_pem",
            Self::NoCertificates => "tls_no_certificates",
            Self::Rustls { .. } => "tls_config",
            Self::Bind { .. } => "tls_bind",
        }
    }
}

impl From<TlsError> for StartError {
    /// A bind failure is a dependency problem (exit 3); everything else is configuration (exit 2).
    fn from(err: TlsError) -> Self {
        match err {
            TlsError::Bind { .. } => Self::dependency("tls listener", err),
            other => Self::Config(ConfigError::invalid("tls", other.to_string())),
        }
    }
}

/// Everything needed to build a hardened rustls server config.
///
/// Fixed policy (not configurable): TLS 1.3 only, `aws-lc-rs` crypto, no client certificates, no 0-RTT
/// early data. Defaults: ALPN `h2` then `http/1.1`, 10 s handshake timeout, 1024 concurrent
/// handshakes, PROXY protocol off.
pub struct TlsAcceptorConfig {
    certs: Vec<CertificateDer<'static>>,
    key: PrivateKeyDer<'static>,
    alpn: Vec<Vec<u8>>,
    handshake_timeout: Duration,
    max_concurrent_handshakes: usize,
    proxy_protocol_trusted: Vec<IpNet>,
}

impl fmt::Debug for TlsAcceptorConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TlsAcceptorConfig")
            .field("certs", &self.certs.len())
            .field("key", &"<redacted>")
            .field("alpn", &self.alpn)
            .field("handshake_timeout", &self.handshake_timeout)
            .field("max_concurrent_handshakes", &self.max_concurrent_handshakes)
            .field("proxy_protocol_trusted", &self.proxy_protocol_trusted)
            .finish()
    }
}

impl TlsAcceptorConfig {
    /// Load a PEM certificate chain and a PEM private key (PKCS#8, PKCS#1 or SEC1).
    ///
    /// # Errors
    /// [`TlsError::ParsePem`] / [`TlsError::NoCertificates`] when the documents are unusable.
    pub fn from_pem(cert_pem: &[u8], key_pem: &[u8]) -> Result<Self, TlsError> {
        let certs = CertificateDer::pem_slice_iter(cert_pem)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|source| TlsError::ParsePem {
                what: "certificate",
                source,
            })?;
        if certs.is_empty() {
            return Err(TlsError::NoCertificates);
        }
        let key = PrivateKeyDer::from_pem_slice(key_pem).map_err(|source| TlsError::ParsePem {
            what: "private key",
            source,
        })?;
        Ok(Self {
            certs,
            key,
            alpn: vec![b"h2".to_vec(), b"http/1.1".to_vec()],
            handshake_timeout: DEFAULT_HANDSHAKE_TIMEOUT,
            max_concurrent_handshakes: DEFAULT_MAX_CONCURRENT_HANDSHAKES,
            proxy_protocol_trusted: Vec::new(),
        })
    }

    /// Read both PEM files, then [`Self::from_pem`].
    ///
    /// # Errors
    /// [`TlsError::ReadCert`] / [`TlsError::ReadKey`] on I/O, plus the `from_pem` errors.
    pub fn from_pem_files(cert: &Path, key: &Path) -> Result<Self, TlsError> {
        let cert_pem = std::fs::read(cert).map_err(|source| TlsError::ReadCert {
            path: cert.to_path_buf(),
            source,
        })?;
        let key_pem = std::fs::read(key).map_err(|source| TlsError::ReadKey {
            path: key.to_path_buf(),
            source,
        })?;
        Self::from_pem(&cert_pem, &key_pem)
    }

    /// From the `--tls-cert` / `--tls-key` / `--proxy-protocol-trusted` settings.
    ///
    /// # Errors
    /// As [`Self::from_pem_files`].
    pub fn from_config(cfg: &mbr_config::types::TlsConfig) -> Result<Self, TlsError> {
        Self::from_pem_files(&cfg.cert, &cfg.key)
            .map(|this| this.proxy_protocol_trusted(cfg.proxy_protocol_trusted.clone()))
    }

    /// Replace the ALPN protocol list (default `h2`, `http/1.1`), in preference order.
    #[must_use]
    pub fn alpn<I, P>(mut self, protocols: I) -> Self
    where
        I: IntoIterator<Item = P>,
        P: Into<Vec<u8>>,
    {
        self.alpn = protocols.into_iter().map(Into::into).collect();
        self
    }

    /// Time a client has to complete the PROXY header and TLS handshake (default 10 s).
    #[must_use]
    pub const fn handshake_timeout(mut self, timeout: Duration) -> Self {
        self.handshake_timeout = timeout;
        self
    }

    /// Handshakes allowed in flight at once (default 1024; minimum 1). Extra connections wait.
    #[must_use]
    pub const fn max_concurrent_handshakes(mut self, max: usize) -> Self {
        self.max_concurrent_handshakes = if max == 0 { 1 } else { max };
        self
    }

    /// Enable PROXY protocol v2 for connections from these networks. Empty disables it.
    #[must_use]
    pub fn proxy_protocol_trusted(mut self, networks: Vec<IpNet>) -> Self {
        self.proxy_protocol_trusted = networks;
        self
    }

    /// Networks allowed to send a PROXY header; empty when the protocol is off.
    #[must_use]
    pub fn trusted_proxies(&self) -> &[IpNet] {
        &self.proxy_protocol_trusted
    }

    pub(crate) const fn handshake_timeout_value(&self) -> Duration {
        self.handshake_timeout
    }

    pub(crate) const fn max_concurrent_handshakes_value(&self) -> usize {
        self.max_concurrent_handshakes
    }

    /// Build the rustls config: installs the `aws-lc-rs` provider, TLS 1.3 only, no client auth,
    /// ALPN as configured, early data disabled.
    ///
    /// # Errors
    /// [`TlsError::Rustls`] if rustls rejects the key pair.
    pub fn build(&self) -> Result<Arc<ServerConfig>, TlsError> {
        crate::install_crypto_provider();
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let mut config = ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|source| TlsError::Rustls { source })?
            .with_no_client_auth()
            .with_single_cert(self.certs.clone(), self.key.clone_key())
            .map_err(|source| TlsError::Rustls { source })?;
        config.alpn_protocols.clone_from(&self.alpn);
        config.max_early_data_size = 0;
        Ok(Arc::new(config))
    }
}
