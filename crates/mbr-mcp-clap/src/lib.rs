//! Serve a clap CLI's subcommands as MCP tools.
//!
//! [`Bridge`] walks a `clap::Command` and turns every leaf subcommand into a tool whose input
//! schema mirrors its arguments. [`ClapServer`] serves those tools: a call becomes an argv,
//! is parsed by clap (with `env` fallbacks disabled, so the server's environment never leaks
//! into a call) and runs the CLI's own handler. Add [`McpArgs`] to the CLI to get
//! `mcp serve`, `mcp install` and `mcp uninstall`.
//!
//! ```no_run
//! use clap::Parser as _;
//! use mbr_mcp_clap::{HandlerResult, McpArgs, Output};
//! use std::io::Write as _;
//!
//! #[derive(clap::Parser)]
//! struct Cli {
//!     #[arg(long, global = true)]
//!     verbose: bool,
//!     #[command(subcommand)]
//!     cmd: Cmd,
//! }
//!
//! #[derive(clap::Subcommand)]
//! enum Cmd {
//!     /// Apply pending migrations.
//!     Migrate {
//!         #[arg(long)]
//!         steps: Option<u32>,
//!     },
//!     /// Serve or register this CLI as an MCP server.
//!     #[command(subcommand)]
//!     Mcp(McpArgs),
//! }
//!
//! async fn run(cli: Cli, out: &mut Output) -> HandlerResult {
//!     match cli.cmd {
//!         Cmd::Migrate { steps } => writeln!(out, "migrating {steps:?}")?,
//!         Cmd::Mcp(_) => unreachable!("handled in main"),
//!     }
//!     Ok(())
//! }
//!
//! #[tokio::main]
//! async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
//!     let cli = Cli::parse();
//!     if let Cmd::Mcp(args) = cli.cmd {
//!         return Ok(mbr_mcp_clap::serve::<Cli, _>(args, run).await?);
//!     }
//!     run(cli, &mut Output::stdout()).await
//! }
//! ```
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod argv;
mod bridge;
mod error;
mod handler;
mod mcp_args;
mod output;
mod schema;
mod server;

pub use argv::{argv_for, parse_without_env, render_clap_error};
pub use bridge::{Annotations, Bridge, ToolSpec};
pub use error::{Error, Result};
pub use handler::{Handler, HandlerFn, HandlerResult, SyncHandler, sync_handler};
pub use mcp_args::{CommonCli, InstallArgs, McpArgs, ServeArgs, register, serve, serve_with};
pub use output::Output;
pub use schema::{ArgKind, ArgSpec, JsonObject, ValueType};
pub use server::{ClapServer, DEFAULT_MAX_BYTES, Mode};
