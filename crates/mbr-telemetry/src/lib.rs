//! Tracing, OTLP export and HTTP instrumentation with hardened, environment-driven defaults.
#![forbid(unsafe_code)]

pub mod config;
mod env;
pub mod error;
pub mod private;

pub use config::{
    LogFormat, LogSink, MakeWriterFn, Protocol, SignalEndpoints, Signals, TelemetryConfig,
    TelemetryConfigBuilder,
};
pub use error::{Result, TelemetryError};
pub use private::{Resolver, StdResolver, is_private};
