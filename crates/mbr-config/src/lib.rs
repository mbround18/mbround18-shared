//! Configuration for mbround18 services: secrets from `NAME` / `NAME_FILE` / `NAME_BASE64`,
//! a layered TOML + env + CLI [`Loader`] (feature `figment`), flattenable `clap` argument groups
//! (feature `clap`) and stable startup exit codes ([`Exit`], [`StartError`]).
//!
//! The core is synchronous and reads nothing on its own: every entry point is bound to a
//! [`Lookup`] (process environment or `HashMap`) and a [`FileReader`] (`std::fs` or [`MemFs`]),
//! so tests never touch the process environment.

#![forbid(unsafe_code)]

pub mod env;
mod error;
mod fs;
mod lookup;
pub mod redact;
mod resolver;
mod start;
pub mod types;
mod validate;

#[cfg(feature = "clap")]
pub mod args;
#[cfg(feature = "figment")]
pub mod check_config;
#[cfg(feature = "figment")]
mod loader;
#[cfg(feature = "figment")]
pub use check_config::run_check_config;
#[cfg(feature = "figment")]
pub use loader::{Loader, LookupEnv};

pub use error::{ConfigError, Result};
pub use fs::{FileReader, MemFs, StdFs};
pub use lookup::{Lookup, ProcessEnv};
pub use resolver::{Resolver, Source};
pub use start::{Exit, StartError, StartResult};
pub use validate::Validate;
