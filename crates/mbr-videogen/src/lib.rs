//! Video-generation port (skeleton; filled in by spec 023's tasks).
#![forbid(unsafe_code)]

mod error;
#[cfg(feature = "local")]
pub mod local;
#[cfg(feature = "mem")]
mod mem;
#[cfg(feature = "testkit")]
pub mod testkit;
mod types;
