//! TLS termination (`TlsListener`) and the plain-port redirect (`RedirectListener`).
//!
//! TLS 1.3 only with `aws-lc-rs`, ALPN `h2`/`http/1.1`, a handshake timeout, a concurrency cap and
//! optional PROXY protocol v2 from trusted balancers.
//!
//! ```no_run
//! use mbr_server::tls::{TlsAcceptorConfig, TlsListener};
//! # async fn run(tls: mbr_config::types::TlsConfig, router: axum::Router) -> Result<(), mbr_config::StartError> {
//! let cfg = TlsAcceptorConfig::from_config(&tls)?;
//! let listener = TlsListener::bind("0.0.0.0:8443".parse().unwrap(), cfg).await?;
//! mbr_server::serve(listener, router, mbr_server::shutdown_signal()).await?;
//! # Ok(()) }
//! ```

mod config;
pub mod proxy;
mod redirect;

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use ipnet::IpNet;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, Semaphore, mpsc};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;

pub use config::{
    DEFAULT_HANDSHAKE_TIMEOUT, DEFAULT_MAX_CONCURRENT_HANDSHAKES, TlsAcceptorConfig, TlsError,
};
pub use redirect::{RedirectListener, redirect_router};

use crate::accept::Accept;
use crate::serve::TARGET;
use proxy::ProxyHeader;

type Ready = (TlsStream<TcpStream>, SocketAddr);

/// Shared by the accept loop and every in-flight handshake task.
struct Shared {
    acceptor: TlsAcceptor,
    permits: Semaphore,
    handshake_timeout: Duration,
    trusted: Box<[IpNet]>,
}

/// A TCP listener whose connections are handed to `serve` only after a successful TLS handshake.
///
/// Handshakes run concurrently in their own tasks (at most `max_concurrent_handshakes` at a
/// time; the rest queue), so a slow or silent client never blocks the accept loop. Failed
/// handshakes are logged at `debug` and never reach the router.
pub struct TlsListener {
    inner: TcpListener,
    shared: Arc<Shared>,
    tx: mpsc::Sender<Ready>,
    rx: Mutex<mpsc::Receiver<Ready>>,
}

impl std::fmt::Debug for TlsListener {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TlsListener")
            .field("local_addr", &self.inner.local_addr().ok())
            .field("handshake_timeout", &self.shared.handshake_timeout)
            .field("proxy_protocol_trusted", &self.shared.trusted)
            .finish_non_exhaustive()
    }
}

impl TlsListener {
    /// Wrap an already-bound listener.
    ///
    /// # Errors
    /// [`TlsError::Rustls`] if the certificate/key pair is rejected.
    pub fn new(inner: TcpListener, cfg: &TlsAcceptorConfig) -> Result<Self, TlsError> {
        let server_config = cfg.build()?;
        let (tx, rx) = mpsc::channel(64);
        Ok(Self {
            inner,
            shared: Arc::new(Shared {
                acceptor: TlsAcceptor::from(server_config),
                permits: Semaphore::new(cfg.max_concurrent_handshakes_value()),
                handshake_timeout: cfg.handshake_timeout_value(),
                trusted: cfg.trusted_proxies().into(),
            }),
            tx,
            rx: Mutex::new(rx),
        })
    }

    /// Bind `addr` and wrap it.
    ///
    /// # Errors
    /// [`TlsError::Bind`] when the socket cannot be bound, else as [`Self::new`].
    pub async fn bind(addr: SocketAddr, cfg: TlsAcceptorConfig) -> Result<Self, TlsError> {
        let inner = TcpListener::bind(addr)
            .await
            .map_err(|source| TlsError::Bind { addr, source })?;
        Self::new(inner, &cfg)
    }

    /// The address this listener is bound to.
    ///
    /// # Errors
    /// When the OS cannot report the local address.
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.inner.local_addr()
    }
}

impl Accept for TlsListener {
    type Io = TlsStream<TcpStream>;

    async fn accept(&self) -> io::Result<(Self::Io, SocketAddr)> {
        let mut rx = self.rx.lock().await;
        let next = loop {
            tokio::select! {
                biased;
                ready = rx.recv() => {
                    // `self.tx` is alive for as long as `self`, so `recv` cannot yield `None`.
                    if let Some(ready) = ready {
                        break Ok(ready);
                    }
                }
                accepted = self.inner.accept() => {
                    match accepted {
                        Ok((tcp, peer)) => {
                            let shared = Arc::clone(&self.shared);
                            let tx = self.tx.clone();
                            tokio::spawn(handshake(shared, tcp, peer, tx));
                        }
                        Err(e) => break Err(e),
                    }
                }
            }
        };
        drop(rx);
        next
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.inner.local_addr()
    }

    fn is_tls(&self) -> bool {
        true
    }
}

async fn handshake(
    shared: Arc<Shared>,
    mut tcp: TcpStream,
    peer: SocketAddr,
    tx: mpsc::Sender<Ready>,
) {
    // The semaphore is never closed, so this cannot fail.
    let Ok(_permit) = shared.permits.acquire().await else {
        return;
    };
    let proxied = !shared.trusted.is_empty();
    if proxied && !shared.trusted.iter().any(|net| net.contains(&peer.ip())) {
        tracing::debug!(target: TARGET, peer = %peer, "untrusted proxy peer");
        return;
    }
    let result = tokio::time::timeout(shared.handshake_timeout, async {
        let client = if proxied {
            match proxy::read_header(&mut tcp).await? {
                ProxyHeader::Proxy { src, .. } => src,
                ProxyHeader::Local => peer,
            }
        } else {
            peer
        };
        let tls = shared.acceptor.accept(tcp).await?;
        Ok::<Ready, io::Error>((tls, client))
    })
    .await;
    match result {
        Ok(Ok(ready)) => {
            // The listener was dropped (shutdown): drop the connection too.
            let _ = tx.send(ready).await;
        }
        Ok(Err(error)) => {
            tracing::debug!(target: TARGET, peer = %peer, error = %error, "tls handshake failed");
        }
        Err(_) => {
            tracing::debug!(
                target: TARGET,
                peer = %peer,
                timeout_secs = shared.handshake_timeout.as_secs_f64(),
                "tls handshake timed out"
            );
        }
    }
}
