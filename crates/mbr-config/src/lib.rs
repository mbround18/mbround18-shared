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
mod resolver;
mod validate;

pub use error::{ConfigError, Result};
pub use fs::{FileReader, MemFs, StdFs};
pub use lookup::{Lookup, ProcessEnv};
pub use resolver::{Resolver, Source};
pub use validate::Validate;
