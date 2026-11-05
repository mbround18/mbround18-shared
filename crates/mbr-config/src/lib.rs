//! Configuration for mbround18 services: secrets from `NAME` / `NAME_FILE` / `NAME_BASE64`,
//! a layered TOML + env + CLI [`Loader`] (feature `figment`), flattenable `clap` argument groups
//! (feature `clap`) and stable startup exit codes ([`Exit`], [`StartError`]).
//!
//! The core is synchronous and reads nothing on its own: every entry point is bound to a
//! [`Lookup`] (process environment or `HashMap`) and a [`FileReader`] (`std::fs` or [`MemFs`]),
//! so tests never touch the process environment.
//!
//! # Wiring
//!
//! ```rust
//! # #[cfg(all(feature = "clap", feature = "figment"))] {
//! use std::collections::HashMap;
//! use mbr_config::args::{DatabaseArgs, ListenArgs};
//! use mbr_config::types::ListenConfig;
//! use mbr_config::{ConfigError, Exit, Loader, StartResult, Validate};
//!
//! #[derive(clap::Parser, serde::Serialize)]
//! struct Cli {
//!     #[command(flatten)] listen: ListenArgs,
//!     #[command(flatten)] #[serde(skip)] database: DatabaseArgs,
//!     #[command(subcommand)] #[serde(skip)] command: Option<Command>,
//! }
//! #[derive(clap::Subcommand)]
//! enum Command { /// Load and validate config, print it redacted, exit 0/2
//!     CheckConfig }
//!
//! #[derive(Default, serde::Deserialize, serde::Serialize)]
//! #[serde(default, deny_unknown_fields)]
//! struct Settings { listen: ListenConfig, drain_timeout_secs: u64 }
//! impl Validate for Settings {
//!     fn validate(&self) -> Result<(), ConfigError> {
//!         (self.drain_timeout_secs > 0).then_some(())
//!             .ok_or_else(|| ConfigError::invalid("drain_timeout_secs", "must be > 0"))
//!     }
//! }
//!
//! fn run(cli: Cli, loader: Loader<HashMap<String, String>>) -> StartResult {
//!     if matches!(cli.command, Some(Command::CheckConfig)) {
//!         // In a binary: `return Exit::from_code(mbr_config::run_check_config::<Settings, _>(loader));`
//!     }
//!     let settings: Settings = loader.load()?;     // ConfigError → exit 2
//!     assert_eq!(settings.listen.addr.port(), 9001);
//!     let _db_url = cli.database.url();            // DATABASE_URL | _FILE | _BASE64
//!     Ok(())
//! }
//!
//! // Hermetic: a HashMap stands in for the process environment. In `main`, use
//! // `Loader::new("APP").file_opt("config.toml").env().cli(&cli)` and `fn main() -> Exit { run(..).into() }`.
//! let cli = <Cli as clap::Parser>::try_parse_from(["svc", "--port", "9001"]).unwrap();
//! let env = HashMap::from([("APP_DRAIN_TIMEOUT_SECS".to_owned(), "30".to_owned())]);
//! let loader = Loader::new("APP").lookup(env).env().cli(&cli);
//! let exit: Exit = run(cli, loader).into();
//! # let _ = exit;
//! # }
//! ```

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
