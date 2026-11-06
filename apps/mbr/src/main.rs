//! `mbr`: generate and maintain projects built on the `mbr-*` crates.
//!
//! Every subcommand is also an MCP tool (`mbr mcp serve`).
#![forbid(unsafe_code)]

mod cli;
mod commands;
mod error;
mod feeds;

use std::process::ExitCode;

use clap::Parser as _;

use crate::cli::{Cli, Cmd};

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    if let Cmd::Mcp(args) = cli.cmd {
        let served = match cli::bridge() {
            Ok(bridge) => mbr_mcp_clap::serve_with(bridge, args, commands::run).await,
            Err(err) => Err(err),
        };
        return match served {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => report(&err),
        };
    }
    match commands::run(cli, &mut mbr_mcp_clap::Output::stdout()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => report(&*err),
    }
}

fn report(err: &(dyn std::error::Error + 'static)) -> ExitCode {
    eprintln!("error: {err}");
    ExitCode::from(error::exit_code(err))
}
