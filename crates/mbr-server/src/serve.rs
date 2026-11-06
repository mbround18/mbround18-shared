//! The accept loop: hyper-util `auto` connections under a `GracefulShutdown`.

use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Router;
use axum::extract::ConnectInfo;
use hyper::body::Incoming;
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use hyper_util::server::conn::auto;
use hyper_util::server::graceful::GracefulShutdown;
use hyper_util::service::TowerToHyperService;
use tower::ServiceExt as _;

use crate::accept::{Accept, AcceptBackoff};
use crate::io::{FirstByte, silent_for};
use crate::{ServeError, ServeOptions, install_crypto_provider};

/// `tracing` target of every line this crate logs.
pub(crate) const TARGET: &str = "mbr_server";

/// Serve `router` on `listener` until `shutdown` resolves, with [`ServeOptions::default`].
///
/// # Errors
/// [`ServeError::LocalAddr`] if the listener cannot report its address.
pub async fn serve<A: Accept>(
    listener: A,
    router: Router,
    shutdown: impl Future<Output = ()> + Send,
) -> Result<(), ServeError> {
    serve_with(listener, router, shutdown, ServeOptions::default()).await
}

/// Serve `router` on `listener` until `shutdown` resolves, then drain.
///
/// A connection that sends nothing is closed after `header_read_timeout`; one that has started a
/// request head gets hyper's own `header_read_timeout` on top to finish it.
///
/// Shutdown order: readiness `serving = false` → stop accepting → drain in-flight requests for
/// at most `drain_timeout` → `on_shutdown` hooks → telemetry guard flush → `Ok(())`.
///
/// # Errors
/// [`ServeError::LocalAddr`] if the listener cannot report its address.
#[allow(clippy::too_many_lines)]
pub async fn serve_with<A: Accept>(
    listener: A,
    router: Router,
    shutdown: impl Future<Output = ()> + Send,
    opts: ServeOptions,
) -> Result<(), ServeError> {
    install_crypto_provider();
    let addr = listener
        .local_addr()
        .map_err(|source| ServeError::LocalAddr { source })?;
    let ServeOptions {
        header_read_timeout,
        drain_timeout,
        #[cfg(feature = "health")]
        health,
        #[cfg(feature = "telemetry")]
        telemetry,
        on_shutdown,
    } = opts;

    #[cfg(feature = "health")]
    let (router, serving) = match health {
        Some(h) => {
            let (probes, serving) = h.into_parts();
            (router.merge(probes), Some(serving))
        }
        None => (router, None),
    };

    let mut builder = auto::Builder::new(TokioExecutor::new());
    builder
        .http1()
        .timer(TokioTimer::new())
        .header_read_timeout(header_read_timeout);
    builder.http2().timer(TokioTimer::new());
    let builder = Arc::new(builder);

    let graceful = GracefulShutdown::new();
    let in_flight = Arc::new(AtomicUsize::new(0));
    let mut backoff = AcceptBackoff::new();
    let mut shutdown = pin!(shutdown);

    #[cfg(feature = "health")]
    if let Some(serving) = &serving {
        serving.set(crate::spec::SERVING_FLAG, true);
    }
    tracing::info!(
        target: TARGET,
        addr = %addr,
        tls = listener.is_tls(),
        drain_timeout_secs = drain_timeout.as_secs(),
        "listening"
    );

    loop {
        let accepted = tokio::select! {
            biased;
            () = &mut shutdown => break,
            accepted = listener.accept() => accepted,
        };
        match accepted {
            Ok((io, peer)) => {
                backoff.on_success();
                let service =
                    router
                        .clone()
                        .map_request(move |mut req: http::Request<Incoming>| {
                            req.extensions_mut().insert(ConnectInfo(peer));
                            req
                        });
                let (io, seen) = FirstByte::new(io);
                let conn = builder
                    .serve_connection_with_upgrades(
                        TokioIo::new(io),
                        TowerToHyperService::new(service),
                    )
                    .into_owned();
                let watched = graceful.watch(conn);
                let counter = Arc::clone(&in_flight);
                counter.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(async move {
                    tokio::select! {
                        result = watched => {
                            if let Err(e) = result {
                                tracing::debug!(target: TARGET, peer = %peer, error = %e, "connection ended with error");
                            }
                        }
                        () = silent_for(seen, header_read_timeout) => {
                            tracing::debug!(target: TARGET, peer = %peer, "closing silent connection");
                        }
                    }
                    counter.fetch_sub(1, Ordering::SeqCst);
                });
            }
            Err(e) => {
                if let Some(delay) = backoff.on_error(&e) {
                    if backoff.should_warn() {
                        if AcceptBackoff::is_fd_limit(&e) {
                            tracing::warn!(target: TARGET, error = %e, "accept failed: file descriptor limit reached; backing off");
                        } else {
                            tracing::warn!(target: TARGET, error = %e, "accept failed; backing off");
                        }
                    }
                    tokio::select! {
                        biased;
                        () = &mut shutdown => break,
                        () = tokio::time::sleep(delay) => {}
                    }
                }
            }
        }
    }

    #[cfg(feature = "health")]
    if let Some(serving) = &serving {
        serving.set(crate::spec::SERVING_FLAG, false);
    }
    drop(listener);
    tracing::info!(target: TARGET, in_flight = in_flight.load(Ordering::SeqCst), "draining");
    if tokio::time::timeout(drain_timeout, graceful.shutdown())
        .await
        .is_ok()
    {
        tracing::info!(target: TARGET, "stopped");
    } else {
        tracing::warn!(
            target: TARGET,
            remaining = in_flight.load(Ordering::SeqCst),
            drain_timeout_secs = drain_timeout.as_secs(),
            "drain timeout"
        );
    }
    for hook in on_shutdown {
        hook();
    }
    #[cfg(feature = "telemetry")]
    if let Some(guard) = telemetry {
        guard.shutdown().await;
    }
    Ok(())
}
