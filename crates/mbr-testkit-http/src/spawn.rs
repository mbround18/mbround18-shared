//! Serve a `Router` on a real loopback port for clients that need a socket.

use std::io;
use std::net::SocketAddr;

use axum::Router;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

/// Serve `app` on `127.0.0.1:0`.
///
/// # Panics
/// If the loopback listener cannot be bound.
pub async fn spawn(app: Router) -> ServerHandle {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind 127.0.0.1:0");
    spawn_with(app, listener).await
}

/// Serve `app` on the caller's `listener`. The server runs as a task on the current runtime, so
/// this works on both current-thread and multi-thread flavours.
///
/// # Panics
/// If the listener has no local address.
pub async fn spawn_with(app: Router, listener: TcpListener) -> ServerHandle {
    let addr = listener.local_addr().expect("listener has a local address");
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let task = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = shutdown_rx.await;
            })
            .await
    });
    ServerHandle {
        addr,
        shutdown_tx: Some(shutdown_tx),
        task: Some(task),
    }
}

/// A running test server. Call [`ServerHandle::shutdown`] for a graceful stop; dropping the
/// handle aborts the server task instead.
#[derive(Debug)]
pub struct ServerHandle {
    /// The bound address.
    pub addr: SocketAddr,
    shutdown_tx: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<io::Result<()>>>,
}

impl ServerHandle {
    /// `http://127.0.0.1:{port}{path}`.
    #[must_use]
    pub fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }

    /// Signal graceful shutdown and wait for the server task to finish. Resolves promptly when
    /// connections are idle.
    ///
    /// # Panics
    /// If the server task panicked or returned an I/O error.
    pub async fn shutdown(mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(task) = self.task.take() {
            task.await
                .expect("server task did not panic")
                .expect("server exited cleanly");
        }
    }
}

impl Drop for ServerHandle {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}
