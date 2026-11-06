//! [`spawn`]: the production accept loop on a loopback port, for tests that need a real socket.

use std::net::SocketAddr;
use std::time::Duration;

use axum::Router;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use crate::{ServeError, ServeOptions, serve_with};

/// Drain budget `spawn` uses so a test never waits long on a stuck request.
pub const SPAWN_DRAIN_TIMEOUT: Duration = Duration::from_secs(1);

/// Serve `router` on `127.0.0.1:0` with [`ServeOptions::default`] and a 1 s drain.
///
/// Unlike `mbr_testkit_http::spawn` this runs the real loop: header timeout, graceful drain,
/// `ConnectInfo`, readiness flip. Use it when a test needs exactly that behaviour.
///
/// # Errors
/// [`ServeError::Bind`] if no loopback port is available.
pub async fn spawn(router: Router) -> Result<ServerHandle, ServeError> {
    spawn_with(
        router,
        ServeOptions::default().drain_timeout(SPAWN_DRAIN_TIMEOUT),
    )
    .await
}

/// Serve `router` on `127.0.0.1:0` with explicit options.
///
/// # Errors
/// [`ServeError::Bind`] if no loopback port is available.
pub async fn spawn_with(router: Router, opts: ServeOptions) -> Result<ServerHandle, ServeError> {
    let addr: SocketAddr = ([127, 0, 0, 1], 0).into();
    let listener = TcpListener::bind(addr)
        .await
        .map_err(|source| ServeError::Bind { addr, source })?;
    let addr = listener
        .local_addr()
        .map_err(|source| ServeError::LocalAddr { source })?;
    let (shutdown_tx, shutdown_rx) = oneshot::channel();
    let task = tokio::spawn(async move {
        serve_with(
            listener,
            router,
            async {
                // Either an explicit `shutdown()` or a dropped handle ends the loop.
                let _ = shutdown_rx.await;
            },
            opts,
        )
        .await
    });
    Ok(ServerHandle {
        addr,
        shutdown_tx: Some(shutdown_tx),
        task,
    })
}

/// A running [`spawn`]ed server. Dropping it without [`shutdown`](Self::shutdown) aborts the task.
#[derive(Debug)]
pub struct ServerHandle {
    addr: SocketAddr,
    shutdown_tx: Option<oneshot::Sender<()>>,
    task: JoinHandle<Result<(), ServeError>>,
}

impl ServerHandle {
    /// The bound loopback address.
    #[must_use]
    pub const fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// `http://127.0.0.1:{port}{path}`.
    #[must_use]
    pub fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }

    /// Trigger graceful shutdown and wait for the server task to finish draining.
    ///
    /// # Errors
    /// [`ServeError::Join`] if the server task panicked.
    pub async fn shutdown(mut self) -> Result<(), ServeError> {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        match (&mut self.task).await {
            Ok(result) => result,
            Err(source) => Err(ServeError::Join { source }),
        }
    }
}

impl Drop for ServerHandle {
    fn drop(&mut self) {
        if self.shutdown_tx.is_some() {
            self.task.abort();
        }
    }
}
