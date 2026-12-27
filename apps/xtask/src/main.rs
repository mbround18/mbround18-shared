//! Repository automation for mbround18-shared. Invoked through the Makefile.

mod changelog;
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
    /// Check the entries in changelog.d and print them, or move them into CHANGELOG.md.
    Changelog {
        /// Cut this version: move every entry under it and delete the entry files.
        #[arg(long, requires = "date")]
        release: Option<String>,
        /// The release date, as YYYY-MM-DD.
        #[arg(long, requires = "release")]
        date: Option<String>,
        /// Workspace root (defaults to the current directory).
        #[arg(long, default_value = ".")]
        root: PathBuf,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Llms { check, root } => llms::run(&root, check),
        Command::Changelog {
            release: Some(version),
            date: Some(date),
            root,
        } => changelog::release(&root, &version, &date),
        Command::Changelog { root, .. } => changelog::preview(&root),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::FAILURE
        }
    }
}
