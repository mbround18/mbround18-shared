//! Tracing, OTLP export and HTTP instrumentation with hardened, environment-driven defaults.
//!
//! ```no_run
//! # async fn run() {
//! let config = mbr_telemetry::TelemetryConfig::from_env("APP")
//!     .into_builder()
//!     .service_version(env!("CARGO_PKG_VERSION"))
//!     .finish();
//! let guard = mbr_telemetry::init(config);
//! tracing::info!("up");
//! guard.shutdown().await;
//! # }
//! ```
#![forbid(unsafe_code)]

use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(feature = "axum")]
pub mod axum;
#[cfg(feature = "metrics-text")]
pub mod bridge;
pub mod config;
/// Variable names this crate reads; see [`env::PREFIXED_KEYS`].
pub mod env;
pub mod error;
#[cfg(feature = "otlp")]
mod exporters;
mod guard;
mod noise;
mod panic_hook;
pub mod private;
#[cfg(feature = "otlp")]
pub mod propagation;
#[cfg(feature = "otlp")]
mod resource;
mod subscriber;
#[cfg(feature = "testing")]
pub mod testing;

pub use config::{
    LogFormat, LogSink, MakeWriterFn, Protocol, SignalEndpoints, Signals, TelemetryConfig,
    TelemetryConfigBuilder,
};
pub use error::{Result, TelemetryError};
pub use guard::Guard;
pub use private::{Resolver, StdResolver, is_private};

static INIT: AtomicBool = AtomicBool::new(false);
static EXPORTING: AtomicBool = AtomicBool::new(false);

pub(crate) const INIT_TARGET: &str = "mbr_telemetry::init";

/// Whether `init` installed exporters. Informational; the span layer is correct either way.
#[must_use]
pub fn is_exporting() -> bool {
    EXPORTING.load(Ordering::Acquire)
}

/// Install telemetry; never fails and never panics.
///
/// Any problem (invalid endpoint, missing runtime, exporter build error, feature not compiled)
/// degrades to console logging with one `warn!`. A second call returns [`Guard::noop`] and warns.
// The contract takes the config by value so callers cannot reuse one after install.
#[allow(clippy::needless_pass_by_value)]
pub fn init(config: TelemetryConfig) -> Guard {
    match install(&config, false) {
        Ok(guard) => guard,
        Err(TelemetryError::AlreadyInitialised) => {
            tracing::warn!(target: INIT_TARGET, "telemetry already initialised; ignoring second init");
            Guard::noop()
        }
        Err(e) => {
            // `install(.., false)` only fails strictly when the global subscriber is taken.
            tracing::warn!(target: INIT_TARGET, error = %e, code = e.code(), "telemetry not installed");
            Guard::noop()
        }
    }
}

/// Install telemetry, returning the first problem instead of degrading. Nothing is installed
/// when this returns `Err`, except that `AlreadyInitialised` leaves the earlier install alone.
///
/// # Errors
/// [`TelemetryError::AlreadyInitialised`], [`TelemetryError::NoRuntime`],
/// [`TelemetryError::InvalidEndpoint`], [`TelemetryError::PublicEndpoint`],
/// [`TelemetryError::FeatureNotCompiled`] or [`TelemetryError::Exporter`].
#[allow(clippy::needless_pass_by_value)]
pub fn try_init(config: TelemetryConfig) -> Result<Guard> {
    install(&config, true)
}

fn install(config: &TelemetryConfig, strict: bool) -> Result<Guard> {
    if INIT
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Err(TelemetryError::AlreadyInitialised);
    }
    let outcome = install_inner(config, strict);
    if outcome.is_err() {
        INIT.store(false, Ordering::Release);
    }
    outcome
}

fn install_inner(config: &TelemetryConfig, strict: bool) -> Result<Guard> {
    let mut deferred = subscriber::Deferred::default();

    #[cfg(feature = "otlp")]
    propagation::install_propagator();

    #[cfg(feature = "otlp")]
    let (providers, problem) = if config.exporting() {
        match build_providers(config) {
            Ok(providers) => (Some(providers), None),
            Err(e) if strict => return Err(e),
            Err(e) => (None, Some(e)),
        }
    } else {
        (None, None)
    };
    #[cfg(not(feature = "otlp"))]
    let problem = if config.exporting() {
        let e = TelemetryError::FeatureNotCompiled {
            feature: "otlp",
            cargo_feature: "otlp-http",
        };
        if strict {
            return Err(e);
        }
        Some(e)
    } else {
        None
    };

    let subscriber = subscriber::compose(
        config,
        #[cfg(feature = "otlp")]
        providers.as_ref(),
        &mut deferred,
    );
    if tracing::subscriber::set_global_default(subscriber).is_err() {
        return Err(TelemetryError::AlreadyInitialised);
    }
    panic_hook::install_panic_hook();

    #[cfg(feature = "otlp")]
    let guard = providers.map_or_else(Guard::console_only, |providers| {
        providers.set_global();
        Guard::with_providers(providers)
    });
    #[cfg(not(feature = "otlp"))]
    let guard = Guard::console_only();
    EXPORTING.store(guard.exporting(), Ordering::Release);

    // Everything below reaches the console through the subscriber installed above.
    for (variable, reason) in &config.invalid_endpoints {
        tracing::warn!(
            target: INIT_TARGET,
            variable,
            reason = %reason,
            "endpoint is not a valid URL; export disabled"
        );
    }
    if let Some(e) = problem {
        tracing::warn!(
            target: INIT_TARGET,
            error = %e,
            code = e.code(),
            "telemetry export disabled; logging to the console only"
        );
    }
    for message in deferred.0 {
        tracing::warn!(target: INIT_TARGET, "{message}");
    }
    if config.service_name == "unknown_service" {
        tracing::warn!(
            target: INIT_TARGET,
            "service name is `unknown_service`; set OTEL_SERVICE_NAME or TelemetryConfigBuilder::service_name"
        );
    }
    tracing::debug!(
        target: INIT_TARGET,
        exporting = guard.exporting(),
        protocol = %config.protocol,
        "telemetry initialised"
    );
    Ok(guard)
}

#[cfg(feature = "otlp")]
fn build_providers(config: &TelemetryConfig) -> Result<guard::Providers> {
    if tokio::runtime::Handle::try_current().is_err() {
        return Err(TelemetryError::NoRuntime);
    }
    config.validate()?;
    let resource = resource::build(config);
    exporters::build_providers(config, &resource)
}
