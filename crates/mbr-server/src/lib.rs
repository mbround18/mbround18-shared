//! Boot an axum router in one call with graceful shutdown, health and telemetry wiring.
//!
//! Module skeleton; filled in by the 005 phases.
#![forbid(unsafe_code)]

mod accept;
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
