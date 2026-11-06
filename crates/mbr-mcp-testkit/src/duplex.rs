//! An in-process client for a handler, with no child process.

use rmcp::{RoleClient, ServerHandler, ServiceExt, service::RunningService};
use tokio::task::JoinHandle;

use crate::{Error, Result};

/// Serves `server` on one end of a `tokio::io::duplex(4096)` pipe and connects an `rmcp`
/// client (`()` handler) to the other end.
///
/// The server runs in the returned task until the client is dropped or cancelled. Must be
/// called inside a Tokio runtime.
///
/// # Errors
///
/// [`Error::Protocol`] if the client's `initialize` handshake fails.
pub async fn duplex_client<S>(server: S) -> Result<(RunningService<RoleClient, ()>, JoinHandle<()>)>
where
    S: ServerHandler + Send + 'static,
{
    let (client_io, server_io) = tokio::io::duplex(4096);
    let task = tokio::spawn(async move {
        if let Ok(running) = server.serve(server_io).await {
            let _ = running.waiting().await;
        }
    });
    let client = ()
        .serve(client_io)
        .await
        .map_err(|e| Error::Protocol(format!("initialize over duplex failed: {e}")))?;
    Ok((client, task))
}
