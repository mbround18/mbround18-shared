//! Roanoke. Every subcommand is also an MCP tool: `roanoke mcp serve` speaks MCP over
//! stdio, `roanoke mcp install` registers it with a client.

use std::io::Write as _;

use clap::{Parser, Subcommand};
use mbr_mcp_clap::{HandlerResult, McpArgs, Output};

#[derive(Parser)]
#[command(name = "roanoke", version, about)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Greet someone.
    Hello {
        /// Who to greet.
        #[arg(long, default_value = "world")]
        name: String,
    },
    /// Serve or register this CLI as an MCP server.
    #[command(subcommand)]
    Mcp(McpArgs),
}

async fn run(cli: Cli, out: &mut Output) -> HandlerResult {
    match cli.cmd {
        Cmd::Hello { name } => {
            writeln!(out, "{}", roanoke_core::greet(&name)?)?;
            Ok(())
        }
        Cmd::Mcp(_) => Err("`mcp` cannot run as a tool".into()),
    }
}

#[tokio::main]
async fn main() -> HandlerResult {
    let cli = Cli::parse();
    if let Cmd::Mcp(args) = cli.cmd {
        return Ok(mbr_mcp_clap::serve::<Cli, _>(args, run).await?);
    }
    run(cli, &mut Output::stdout()).await
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory as _;

    #[test]
    fn cli_is_consistent() {
        super::Cli::command().debug_assert();
    }
}
