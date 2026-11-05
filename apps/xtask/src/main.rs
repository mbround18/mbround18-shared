//! Repository automation for mbround18-shared. Invoked through the Makefile.

mod fragment;
mod llms;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "xtask", about = "mbround18-shared repository automation")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Generate llms.txt and llms-full.txt from workspace metadata and llms.md fragments.
    Llms {
        /// Verify the committed files are current instead of rewriting them; exit 1 on drift.
        #[arg(long)]
        check: bool,
        /// Workspace root (defaults to the current directory).
        #[arg(long, default_value = ".")]
        root: PathBuf,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Llms { check, root } => llms::run(&root, check),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::FAILURE
        }
    }
}
