//! The accept loop: hyper-util `auto` connections under a `GracefulShutdown`.

use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Router;
use axum::extract::ConnectInfo;
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use hyper_util::server::conn::auto;
use tokio::sync::{Semaphore, watch};

use crate::accept::{Accept, AcceptBackoff};
use crate::activity::Activity;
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
/// A connection without an open request is closed after `idle_timeout`, and an HTTP/2 peer that
/// doesn't answer pings is dropped. With `max_connections`, accepting waits for a free slot.
///
/// Shutdown order: readiness `serving = false` → stop accepting → drain in-flight requests for
/// at most `drain_timeout` → `on_shutdown` hooks → telemetry guard flush → `Ok(())`.
///
/// # Errors
/// [`ServeError::LocalAddr`] if the listener cannot report its address.
// `significant_drop_tightening`: a connection holds its slot on purpose, for as long as it lives.
#[allow(clippy::too_many_lines, clippy::significant_drop_tightening)]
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
        http2_ping_interval,
        http2_ping_timeout,
        idle_timeout,
        max_connections,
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
    builder
        .http2()
        .timer(TokioTimer::new())
        .keep_alive_interval(http2_ping_interval)
        .keep_alive_timeout(http2_ping_timeout);
    let builder = Arc::new(builder);

    // Sending tells every connection to finish; `closed` resolves once they all have.
    let (drain, _) = watch::channel(());
    let slots = max_connections.map(|max| Arc::new(Semaphore::new(max)));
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
        let slot = match &slots {
            Some(slots) => tokio::select! {
                biased;
                () = &mut shutdown => break,
                // The semaphore is never closed, so this always yields a slot.
                slot = Arc::clone(slots).acquire_owned() => slot.ok(),
            },
            None => None,
        };
        let accepted = tokio::select! {
            biased;
            () = &mut shutdown => break,
            accepted = listener.accept() => accepted,
        };
        match accepted {
            Ok((io, peer)) => {
                backoff.on_success();
                let activity = Activity::new();
                let idle = activity.idle_for(idle_timeout);
                let still_idle = activity.idle_for(Some(http2_ping_timeout));
                let router = router.clone();
                let service = service_fn(move |mut req: http::Request<Incoming>| {
                    req.extensions_mut().insert(ConnectInfo(peer));
                    activity.call(router.clone(), req)
                });
                let (io, seen) = FirstByte::new(io, slot);
                let conn = builder
                    .serve_connection_with_upgrades(TokioIo::new(io), service)
                    .into_owned();
                let mut draining = drain.subscribe();
                let counter = Arc::clone(&in_flight);
                counter.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(async move {
                    let mut conn = pin!(conn);
                    let ended = tokio::select! {
                        result = conn.as_mut() => Some(result),
                        _ = draining.changed() => {
                            conn.as_mut().graceful_shutdown();
                            tokio::select! {
                                result = conn => Some(result),
                                () = silent_for(seen, header_read_timeout) => None,
                            }
                        }
                        () = idle => {
                            tracing::debug!(target: TARGET, peer = %peer, "closing idle connection");
                            conn.as_mut().graceful_shutdown();
                            // An HTTP/2 peer has to answer that before hyper ends the connection.
                            tokio::select! {
                                result = conn => Some(result),
                                () = still_idle => None,
                            }
                        }
                        () = silent_for(Arc::clone(&seen), header_read_timeout) => {
                            tracing::debug!(target: TARGET, peer = %peer, "closing silent connection");
                            None
                        }
                    };
                    if let Some(Err(e)) = ended {
                        tracing::debug!(target: TARGET, peer = %peer, error = %e, "connection ended with error");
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
    let drained = async {
        // Fails only when no connection is left, which `closed` then reports at once.
        let _ = drain.send(());
        drain.closed().await;
    };
    if tokio::time::timeout(drain_timeout, drained).await.is_ok() {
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
