//! One module per subcommand; [`run`] is the handler for both the CLI and MCP.

mod new;
pub(crate) mod toolchain;

use mbr_mcp_clap::{HandlerResult, Output};

use crate::cli::{Cli, Cmd};

/// Runs `cli`, writing to `out`.
pub(crate) async fn run(cli: Cli, out: &mut Output) -> HandlerResult {
    match cli.cmd {
        Cmd::New(args) => new::run(args, out).await,
        Cmd::Mcp(_) => Err("`mcp` cannot be called as a tool".into()),
    }
}
