//! One module per subcommand; [`run`] is the handler for both the CLI and MCP.

mod add;
mod doctor;
mod new;
mod sync;
pub(crate) mod toolchain;
mod upgrade;

use mbr_mcp_clap::{HandlerResult, Output};

use crate::cli::{Cli, Cmd};

/// Runs `cli`, writing to `out`.
pub(crate) async fn run(cli: Cli, out: &mut Output) -> HandlerResult {
    match cli.cmd {
        Cmd::New(args) => new::run(args, out).await,
        Cmd::Add(args) => add::run(args, out).await,
        Cmd::Sync(args) => sync::run(&args, out),
        Cmd::Upgrade(args) => upgrade::run(args, out).await,
        Cmd::Doctor(args) => doctor::run(args, out).await,
        Cmd::Mcp(_) => Err("`mcp` cannot be called as a tool".into()),
    }
}
