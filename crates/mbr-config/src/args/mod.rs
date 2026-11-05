//! Flattenable `clap::Args` groups (feature `clap`). Flag and env names are a deployment contract;
//! see `specs/002-config/contracts/clap-args.md`.
//!
//! No group sets a clap default: defaults live in the plain structs so the CLI layer of a
//! [`Loader`](crate::Loader) only overlays values the operator actually passed.
//!
//! ```
//! #[derive(clap::Parser, serde::Serialize)]
//! struct Cli {
//!     #[command(flatten)] listen: mbr_config::args::ListenArgs,
//!     #[command(flatten)] static_dir: mbr_config::args::StaticDirArgs,
//!     #[command(flatten)] otel: mbr_config::args::OtelArgs,
//!     #[command(flatten)] database: mbr_config::args::DatabaseArgs,
//!     #[command(flatten)] tls: mbr_config::args::TlsArgs,
//!     #[command(subcommand)] #[serde(skip)] command: Option<Command>,
//! }
//! #[derive(clap::Subcommand)]
//! enum Command { /// Load and validate config, print it redacted, exit 0/2
//!     CheckConfig }
//! ```

mod database;
mod listen;
mod otel;
mod static_dir;
mod tls;

pub use database::DatabaseArgs;
pub use listen::ListenArgs;
pub use otel::OtelArgs;
pub use static_dir::StaticDirArgs;
pub use tls::TlsArgs;

/// clap `value_parser` for durations (`"500ms"`, `"5s"`, `"2m"` or bare seconds).
fn parse_duration(text: &str) -> Result<std::time::Duration, String> {
    crate::types::duration::parse(text).map_err(|e| e.to_string())
}
