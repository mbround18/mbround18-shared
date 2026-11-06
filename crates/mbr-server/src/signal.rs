//! [`shutdown_signal`]: resolve on Ctrl-C or SIGTERM.

use std::future::pending;

use crate::serve::TARGET;

/// Resolves on Ctrl-C (SIGINT) or, on Unix, SIGTERM; logs which one arrived.
///
/// If a handler cannot be registered the error is logged and that arm never resolves.
pub async fn shutdown_signal() {
    let ctrl_c = async {
        match tokio::signal::ctrl_c().await {
            Ok(()) => "SIGINT",
            Err(e) => {
                tracing::error!(target: TARGET, error = %e, "cannot listen for Ctrl-C");
                pending().await
            }
        }
    };
    let signal = tokio::select! {
        name = ctrl_c => name,
        name = terminate() => name,
    };
    tracing::info!(target: TARGET, signal, "shutdown signal received");
}

#[cfg(unix)]
async fn terminate() -> &'static str {
    use tokio::signal::unix::{SignalKind, signal};
    match signal(SignalKind::terminate()) {
        Ok(mut term) => {
            term.recv().await;
            "SIGTERM"
        }
        Err(e) => {
            tracing::error!(target: TARGET, error = %e, "cannot listen for SIGTERM");
            pending().await
        }
    }
}

#[cfg(not(unix))]
async fn terminate() -> &'static str {
    pending().await
}
