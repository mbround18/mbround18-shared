//! Running a handler on stdio with logs on stderr.

use std::sync::Once;

use rmcp::{ServerHandler, ServiceExt};

use crate::{Error, Result, cli::CommonArgs};

/// Installs a stderr-only, ANSI-free `tracing` subscriber filtered by `filter`. An unparsable
/// filter falls back to `info` with one `warn!`. Only the first call in a process does
/// anything.
pub fn init_stderr_tracing(filter: &str) {
    static INIT: Once = Once::new();
    INIT.call_once(|| install(filter));
}

#[cfg(not(feature = "telemetry"))]
fn install(filter: &str) {
    use tracing_subscriber::EnvFilter;
    let (env_filter, invalid) =
        EnvFilter::try_new(filter).map_or_else(|_| (EnvFilter::new("info"), true), |f| (f, false));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(env_filter)
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .try_init();
    if invalid {
        tracing::warn!(filter, "invalid log filter; using info");
    }
}

#[cfg(feature = "telemetry")]
fn install(filter: &str) {
    use mbr_telemetry::{LogSink, TelemetryConfig};
    let guard = mbr_telemetry::init(
        TelemetryConfig::builder()
            .log_filter(filter)
            .log_sink(LogSink::Stderr)
            .finish(),
    );
    // The subscriber lives for the process; a stdio server exits when its client leaves.
    std::mem::forget(guard);
}

/// Serves `server` on stdin/stdout until the client disconnects or the process gets
/// SIGINT/SIGTERM (Ctrl-C only without the `server` feature).
///
/// Logs `starting <name>` with the server's version, `read_only` and `max_bytes` first.
/// Stdout carries JSON-RPC frames only.
///
/// # Errors
///
/// [`Error::Service`] if the handshake or the running service fails.
// False positive since rmcp 3.16: `running.waiting()` consumes `running`, so there is nothing
// left to drop early.
#[allow(clippy::significant_drop_tightening)]
pub async fn serve_stdio<S: ServerHandler>(
    server: S,
    common: &(impl CommonArgs + Sync),
) -> Result<()> {
    init_stderr_tracing(common.log());
    let info = server.get_info();
    tracing::info!(
        version = %info.server_info.version,
        read_only = common.read_only(),
        max_bytes = ?common.max_bytes(),
        "starting {}",
        info.server_info.name
    );
    let running = server
        .serve(rmcp::transport::stdio())
        .await
        .map_err(|e| Error::Service(e.to_string()))?;
    let token = running.cancellation_token();
    let waiting = running.waiting();
    tokio::pin!(waiting);
    tokio::select! {
        done = &mut waiting => {
            done.map_err(|e| Error::Service(e.to_string()))?;
        }
        () = shutdown() => {
            tracing::info!("shutdown signal; stopping");
            token.cancel();
            waiting.await.map_err(|e| Error::Service(e.to_string()))?;
        }
    }
    Ok(())
}

#[cfg(feature = "server")]
async fn shutdown() {
    mbr_server::shutdown_signal().await;
}

#[cfg(not(feature = "server"))]
async fn shutdown() {
    if tokio::signal::ctrl_c().await.is_err() {
        std::future::pending::<()>().await;
    }
}
