//! `mbr-mcp-install add|remove`: register an MCP server with assistant config files.
//!
//! Exit codes: 0 on success, 1 when any target fails, 2 on a usage error.

use std::{collections::BTreeMap, process::ExitCode};

use clap::Parser;
use mbr_config::ProcessEnv;
use mbr_mcp_install::{Entry, Target, install_at, uninstall_at};

/// Merge or remove an `mcpServers` entry in Claude, Gemini and Copilot configs.
#[derive(Debug, Parser)]
#[command(name = "mbr-mcp-install", version, about)]
enum Cli {
    /// Add or update a server entry.
    Add {
        /// Key under `mcpServers`.
        name: String,
        /// Program the assistant launches.
        #[arg(long)]
        command: String,
        /// One argument for the server (repeat for more).
        #[arg(long, allow_hyphen_values = true)]
        args: Vec<String>,
        /// `KEY=VALUE` for the server's environment (repeat for more).
        #[arg(long, value_parser = parse_env)]
        env: Vec<(String, String)>,
        /// Config to write: claude, gemini or copilot (repeat for more).
        #[arg(long, default_value = "claude")]
        targets: Vec<Target>,
    },
    /// Remove a server entry.
    Remove {
        /// Key under `mcpServers`.
        name: String,
        /// Config to edit: claude, gemini or copilot (repeat for more).
        #[arg(long, default_value = "claude")]
        targets: Vec<Target>,
    },
}

fn parse_env(pair: &str) -> Result<(String, String), String> {
    match pair.split_once('=') {
        Some((k, v)) if !k.is_empty() => Ok((k.to_owned(), v.to_owned())),
        _ => Err(format!("`{pair}` is not KEY=VALUE")),
    }
}

fn main() -> ExitCode {
    let (name, targets, entry) = match Cli::parse() {
        Cli::Add {
            name,
            command,
            args,
            env,
            targets,
        } => {
            let entry = Entry {
                name: name.clone(),
                command,
                args,
                env: env.into_iter().collect::<BTreeMap<_, _>>(),
            };
            (name, targets, Some(entry))
        }
        Cli::Remove { name, targets } => (name, targets, None),
    };

    let mut code = ExitCode::SUCCESS;
    for target in targets {
        let result = target.resolve_path(&ProcessEnv).and_then(|path| {
            let changed = match &entry {
                Some(entry) => install_at(entry, &path)?,
                None => uninstall_at(&name, &path)?,
            };
            Ok((path, changed))
        });
        match result {
            Ok((path, changed)) => println!("{target}: {changed} {name} ({})", path.display()),
            Err(e) => {
                eprintln!("{target}: {e}");
                code = ExitCode::FAILURE;
            }
        }
    }
    code
}
