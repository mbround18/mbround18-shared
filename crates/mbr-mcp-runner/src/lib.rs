//! Bounded subprocess runner for MCP servers.
//!
//! Tools never touch `std::process`; they hand a configured [`tokio::process::Command`] to a
//! [`CommandRunner`] and get a [`CommandOutput`] back. [`SystemRunner`] is the production
//! adapter: every call has a deadline, the child is killed when it overruns, stdout and
//! stderr are drained concurrently (so a chatty child cannot deadlock on a full pipe), and
//! stdout is never inherited because it is the MCP channel. Feature `testing` adds
//! `ScriptedRunner`, which replays canned output keyed by argv.
//!
//! A non-zero exit or a timeout is `Ok`; [`Error`] means the process never started.
//!
//! # Wiring example
//!
//! ```no_run
//! use mbr_mcp_runner::{CommandRunner, DEFAULT_TIMEOUT, SystemRunner};
//! use tokio::process::Command;
//!
//! # async fn ps() -> mbr_mcp_runner::Result<()> {
//! let mut cmd = Command::new("docker");
//! cmd.args(["ps", "--format", "{{.Names}}"]).env("DOCKER_CLI_HINTS", "false");
//! let out = SystemRunner.run(cmd, DEFAULT_TIMEOUT, None).await?;
//! if !out.ok() {
//!     eprintln!("docker ps failed: {}", out.failure());
//! }
//! # Ok(())
//! # }
//! ```
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod error;
mod output;
mod runner;
#[cfg(feature = "testing")]
mod scripted;

pub use error::{Error, Result};
pub use output::CommandOutput;
pub use runner::{CommandRunner, DEFAULT_TIMEOUT, DynRunner, SystemRunner};
#[cfg(feature = "testing")]
pub use scripted::{ArgvMatcher, ScriptedRunner};
