//! The command line. Each subcommand is also an MCP tool of the same name.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};
use mbr_gen::{Capability, Kind, License, MbrSource};
use mbr_mcp_clap::{Bridge, McpArgs};

/// Generate and maintain projects built on the `mbr-*` crates.
#[derive(Debug, Parser)]
#[command(name = "mbr", version, about)]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub(crate) cmd: Cmd,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Cmd {
    /// Generate a new project.
    New(NewArgs),
    /// Serve or register `mbr` as an MCP server.
    #[command(subcommand)]
    Mcp(McpArgs),
}

/// Options shared by commands that resolve toolchain versions.
#[derive(Clone, Debug, Args)]
pub(crate) struct ToolchainArgs {
    /// Target the newest LTS line when the system's tool is not LTS.
    #[arg(long)]
    pub(crate) prefer_lts: bool,
    /// Fail (exit 3) instead of warning when a tool is out of support.
    #[arg(long)]
    pub(crate) strict: bool,
    /// Use only the release cache and the embedded snapshot; no network.
    #[arg(long)]
    pub(crate) offline: bool,
}

#[derive(Clone, Debug, Args)]
#[allow(clippy::struct_excessive_bools, reason = "one field per CLI flag")]
pub(crate) struct NewArgs {
    /// Crate and directory name (lower-case, `-`/`_` allowed).
    pub(crate) name: String,
    /// Where to generate; defaults to `./<name>`.
    #[arg(long)]
    pub(crate) dir: Option<PathBuf>,
    /// Project kind.
    #[arg(long, value_enum)]
    pub(crate) kind: Kind,
    /// Capabilities to wire in, comma-separated.
    #[arg(long, value_enum, value_delimiter = ',')]
    pub(crate) with: Vec<Capability>,
    /// Licence for `LICENSE` and `Cargo.toml`.
    #[arg(long, value_enum, default_value_t)]
    pub(crate) license: License,
    /// Print the plan; write nothing.
    #[arg(long)]
    pub(crate) dry_run: bool,
    /// Generate into a non-empty directory, overwriting files with the same paths.
    #[arg(long)]
    pub(crate) force: bool,
    /// `git init` and make the first commit (signed per your git config).
    #[arg(long)]
    pub(crate) git: bool,
    /// Write `rust-toolchain.toml` pinning the chosen Rust version.
    #[arg(long)]
    pub(crate) pin_toolchain: bool,
    #[command(flatten)]
    pub(crate) toolchain: ToolchainArgs,
    /// Where `mbr-*` crates come from: crates-io, git, git=URL@TAG or path=DIR.
    #[arg(long, default_value = "git")]
    pub(crate) mbr_source: MbrSource,
    /// Render from a template directory instead of the built-in set.
    #[arg(long)]
    pub(crate) templates: Option<PathBuf>,
    /// The generation date (`YYYY-MM-DD`), for reproducible output; defaults to today.
    #[arg(long)]
    pub(crate) date: Option<String>,
}

/// The MCP bridge with each tool's annotations.
pub(crate) fn bridge() -> mbr_mcp_clap::Result<Bridge<Cli>> {
    Bridge::<Cli>::new()
}
