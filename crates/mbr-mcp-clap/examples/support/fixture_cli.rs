//! The fixture CLI shared by the `fixture-cli` example and the tests: every arg kind the
//! bridge maps, nested subcommands, one hidden subcommand and the `mcp` subtree.
#![allow(dead_code, unreachable_pub, reason = "each test crate uses a subset")]
#![allow(
    clippy::derive_partial_eq_without_eq,
    clippy::enum_variant_names,
    reason = "fixture shapes are chosen to exercise the bridge, not for style"
)]

use std::io::Write as _;
use std::path::PathBuf;

use clap::{ArgAction, Parser, Subcommand, ValueEnum};
use mbr_mcp_clap::{Annotations, Bridge, HandlerResult, McpArgs, Output};

/// A fixture CLI for mbr-mcp-clap.
#[derive(Debug, PartialEq, Parser)]
#[command(name = "fixture-cli", version)]
pub struct Cli {
    /// Print more detail.
    #[arg(long, global = true)]
    pub verbose: bool,
    /// Directory to run in.
    #[arg(long, global = true)]
    pub cwd: Option<PathBuf>,
    #[command(subcommand)]
    pub cmd: Cmd,
}

#[derive(Debug, PartialEq, Subcommand)]
pub enum Cmd {
    /// Database tasks.
    #[command(subcommand)]
    Db(DbCmd),
    /// Deploy to an environment.
    Deploy(DeployArgs),
    /// Show the current state.
    Status,
    /// Irreversible operations.
    #[command(subcommand)]
    Danger(DangerCmd),
    /// Not for agents.
    #[command(hide = true)]
    HiddenCmd,
    /// Serve or register this CLI as an MCP server.
    #[command(subcommand)]
    Mcp(McpArgs),
}

#[derive(Debug, PartialEq, Subcommand)]
pub enum DbCmd {
    /// Apply pending migrations.
    Migrate {
        /// Print the plan without applying it.
        #[arg(long)]
        dry_run: bool,
        /// Apply at most this many migrations.
        #[arg(long)]
        steps: Option<u32>,
    },
    /// Load seed data.
    Seed {
        /// Seed file to load.
        #[arg(long)]
        file: PathBuf,
    },
}

#[derive(Debug, PartialEq, Subcommand)]
pub enum DangerCmd {
    /// Delete every row.
    Wipe,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Env {
    /// Development.
    Dev,
    /// Production.
    Prod,
}

#[derive(Debug, PartialEq, clap::Args)]
pub struct DeployArgs {
    /// Target environment.
    #[arg(value_enum)]
    pub env: Env,
    /// Image tags to deploy.
    #[arg(long, action = ArgAction::Append)]
    pub tag: Vec<String>,
    /// Less output; repeat for less.
    #[arg(short, action = ArgAction::Count)]
    pub q: u8,
    /// Disable colour.
    #[arg(long = "no-color", action = ArgAction::SetFalse)]
    pub color: bool,
    /// Seconds to wait for rollout.
    #[arg(long, default_value_t = 2.5)]
    pub timeout: f64,
    /// Registry token.
    #[arg(long, env = "FIXTURE_TOKEN")]
    pub token: Option<String>,
    /// Log level offset.
    #[arg(long, allow_hyphen_values = true)]
    pub level: Option<i8>,
    /// Passed through to the deploy tool.
    #[arg(last = true)]
    pub extra: Vec<String>,
}

/// The fixture's bridge: `status` is read-only, `danger wipe` destructive.
pub fn bridge() -> mbr_mcp_clap::Result<Bridge<Cli>> {
    Bridge::<Cli>::new()?
        .annotate("status", Annotations::read_only())?
        .annotate("danger wipe", Annotations::destructive())
}

/// Writes the parsed `Cli` and reports `{"ok": true}`.
#[allow(
    clippy::unused_async,
    reason = "the shape every async handler has; this one needs no await"
)]
pub async fn run(cli: Cli, out: &mut Output) -> HandlerResult {
    write!(out, "{cli:?}")?;
    out.set_structured(serde_json::json!({"ok": true}));
    Ok(())
}
