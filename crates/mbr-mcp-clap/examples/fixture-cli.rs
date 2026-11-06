//! A clap CLI with every argument kind, served as MCP by `fixture-cli mcp serve`.
//!
//! ```text
//! cargo run -p mbr-mcp-clap --example fixture-cli -- deploy dev --tag a
//! cargo run -p mbr-mcp-clap --example fixture-cli -- mcp serve
//! ```
//!
//! `FIXTURE_SUBPROCESS=1` serves in [`Mode::Subprocess`] (each call re-runs this binary).
#[path = "support/fixture_cli.rs"]
mod fixture_cli;

use clap::Parser as _;
use std::time::Duration;

use fixture_cli::{Cli, Cmd, bridge, run};
use mbr_mcp_clap::{Mode, Output};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let cli = Cli::parse();
    if let Cmd::Mcp(args) = cli.cmd {
        let mut bridge = bridge()?;
        if std::env::var_os("FIXTURE_SUBPROCESS").is_some() {
            bridge = bridge.mode(Mode::Subprocess {
                timeout: Duration::from_secs(10),
            });
        }
        return Ok(mbr_mcp_clap::serve_with(bridge, args, run).await?);
    }
    run(cli, &mut Output::stdout()).await
}
