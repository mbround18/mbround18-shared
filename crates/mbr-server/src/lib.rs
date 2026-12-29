//! Boot an axum router in one call with graceful shutdown, health and telemetry wiring.
//!
//! [`serve`] runs a hyper-util accept loop (HTTP/1.1 and HTTP/2 auto-detected) until a shutdown
//! future resolves, then drains in-flight requests, runs hooks and flushes telemetry. [`spawn`]
//! does the same on a loopback port for tests. With the `tls` feature, [`tls::TlsListener`]
//! terminates TLS 1.3 (ring, ALPN `h2`/`http/1.1`, optional PROXY protocol v2) and
//! [`tls::RedirectListener`] answers plain HTTP with a 308 to `https://`.
//!
//! # Quickstart
//!
//! ```no_run
//! use clap::Parser;
//! use mbr_config::StartError;
//! use mbr_config::args::{ListenArgs, OtelArgs, StaticDirArgs};
//! use mbr_health::HealthChecks;
//! use mbr_server::{HealthRoutes, ServeOptions, serve_with, shutdown_signal};
//! use mbr_server_layers::Hardening;
//! use mbr_spa::StaticSite;
//! use mbr_telemetry::TelemetryConfig;
//!
//! #[derive(Parser)]
//! struct Cli {
//!     #[command(flatten)]
//!     listen: ListenArgs,
//!     #[command(flatten)]
//!     static_dir: StaticDirArgs,
//!     #[command(flatten)]
//!     otel: OtelArgs,
//! }
//!
//! #[tokio::main]
//! async fn main() -> Result<(), StartError> {
//!     let cli = Cli::parse();
//!     let guard = mbr_telemetry::init(TelemetryConfig::from(cli.otel));
//!     let mut router = axum::Router::new().route("/api/hello", axum::routing::get(|| async { "hi" }));
//!     // `./dist` is optional; an explicit `--static-dir` / `STATIC_DIR` must exist.
//!     if let Some(site) = StaticSite::try_from_args(&cli.static_dir)? {
//!         router = router.fallback_service(site.into_service());
//!     }
//!     let router = Hardening::from_env()?.apply(router);
//!     let opts = ServeOptions::from_env()? // SHUTDOWN_DRAIN_TIMEOUT
//!         .health(HealthRoutes::new(HealthChecks::new())) // /healthz, /readyz with `serving`
//!         .telemetry(guard); // flushed after the drain
//!     let addr = cli.listen.socket_addr();
//!     let listener = tokio::net::TcpListener::bind(addr)
//!         .await
//!         .map_err(|e| StartError::dependency(format!("bind {addr}"), e))?;
//!     serve_with(listener, router, shutdown_signal(), opts).await?;
//!     Ok(())
//! }
//! ```
//!
//! TLS: enable feature `tls`, add `mbr_config::args::TlsArgs` to the CLI, then wrap the listener
//! in `TlsListener::new(listener, &TlsAcceptorConfig::from_config(&cfg)?)?`. The full version,
//! with `check-config` and a redirect listener, is `apps/example-service`.
#![forbid(unsafe_code)]

mod accept;
mod activity;
mod crypto;
mod error;
mod io;
mod serve;
mod signal;
mod spawn;
mod spec;
#[cfg(feature = "tls")]
pub mod tls;

pub use accept::Accept;
pub use crypto::install_crypto_provider;
pub use error::ServeError;
pub use serve::{serve, serve_with};
pub use signal::shutdown_signal;
pub use spawn::{SPAWN_DRAIN_TIMEOUT, ServerHandle, spawn, spawn_with};
#[cfg(feature = "health")]
pub use spec::{HealthRoutes, SERVING_FLAG};
pub use spec::{SHUTDOWN_DRAIN_TIMEOUT, ServeOptions};
#[cfg(feature = "tls")]
pub use tls::TlsError;
