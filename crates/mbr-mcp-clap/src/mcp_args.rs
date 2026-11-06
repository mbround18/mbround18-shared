//! The `mcp` subcommand a CLI adds to serve or register itself.

use std::io::Write;
use std::path::{Path, PathBuf};

use clap::{Args, CommandFactory, FromArgMatches, Subcommand};
use mbr_config::Lookup;
use mbr_mcp_core::bootstrap::serve_stdio;
use mbr_mcp_core::cli::{CommonArgs as _, ServerDefaults};
use mbr_mcp_install::{Entry, Target};

use crate::Result;
use crate::bridge::Bridge;
use crate::handler::Handler;
use crate::server::{ClapServer, DEFAULT_MAX_BYTES};

mbr_mcp_core::common_cli!(prefix = "MCP");

/// `<cli> mcp serve|install|uninstall`. Add it as a variant of the CLI's subcommand enum:
/// `Mcp(#[command(subcommand)] McpArgs)`.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum McpArgs {
    /// Serve this CLI's subcommands as MCP tools on stdin/stdout.
    Serve(ServeArgs),
    /// Register `<cli> mcp serve` with an assistant's MCP config.
    Install(InstallArgs),
    /// Remove the registration.
    Uninstall(InstallArgs),
}

/// Flags for `mcp serve`.
#[derive(Debug, Clone, Args)]
pub struct ServeArgs {
    /// `--log`, `--max-bytes`, `--read-only` (env `MCP_*`).
    #[command(flatten)]
    pub common: CommonCli,
}

impl PartialEq for ServeArgs {
    fn eq(&self, other: &Self) -> bool {
        self.common.log == other.common.log
            && self.common.max_bytes == other.common.max_bytes
            && self.common.read_only == other.common.read_only
    }
}

impl Eq for ServeArgs {}

/// Flags for `mcp install` and `mcp uninstall`.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct InstallArgs {
    /// Assistant config to edit: claude, gemini or copilot. Repeat for several.
    #[arg(long, action = clap::ArgAction::Append, default_value = "claude")]
    pub target: Vec<Target>,
    /// Key under `mcpServers` (default: the binary name).
    #[arg(long)]
    pub name: Option<String>,
}

/// Runs an `mcp` subcommand for the CLI `C`, calling `handler` for tool calls.
///
/// # Errors
///
/// [`Error::Collision`](crate::Error::Collision) if two subcommands map to one tool name, or
/// the serve/install failure.
pub async fn serve<C, H>(args: McpArgs, handler: H) -> Result<()>
where
    C: CommandFactory + FromArgMatches + Send + 'static,
    H: Handler<C>,
{
    serve_with(Bridge::<C>::new()?, args, handler).await
}

/// [`serve`] with a bridge the caller has annotated or configured.
///
/// # Errors
///
/// As [`serve`].
pub async fn serve_with<C, H>(bridge: Bridge<C>, args: McpArgs, handler: H) -> Result<()>
where
    C: CommandFactory + FromArgMatches + Send + 'static,
    H: Handler<C>,
{
    match args {
        McpArgs::Serve(ServeArgs { common }) => {
            let server = ClapServer::new(bridge, handler)
                .max_bytes(common.max_bytes_or(ServerDefaults::new(DEFAULT_MAX_BYTES)))
                .read_only(common.read_only);
            Ok(serve_stdio(server, &common).await?)
        }
        McpArgs::Install(args) => {
            let exe = std::env::current_exe()?.canonicalize()?;
            register(
                &bridge,
                &args,
                &exe,
                &mbr_config::ProcessEnv,
                &mut std::io::stdout(),
                true,
            )
        }
        McpArgs::Uninstall(args) => {
            let exe = std::env::current_exe()?.canonicalize()?;
            register(
                &bridge,
                &args,
                &exe,
                &mbr_config::ProcessEnv,
                &mut std::io::stdout(),
                false,
            )
        }
    }
}

/// Installs (or with `install = false` removes) `exe <mcp path> serve` in each target's config,
/// resolving config paths through `lookup` and printing `<target>: <changed> <name> (<path>)`.
///
/// # Errors
///
/// [`Error::Install`](crate::Error::Install) or [`Error::Io`](crate::Error::Io).
pub fn register<C>(
    bridge: &Bridge<C>,
    args: &InstallArgs,
    exe: &Path,
    lookup: &impl Lookup,
    out: &mut impl Write,
    install: bool,
) -> Result<()> {
    let name = args.name.clone().unwrap_or_else(|| bridge.bin().to_owned());
    let mut entry = Entry::new(name.clone(), exe.to_string_lossy());
    entry.args = bridge
        .mcp_path()
        .iter()
        .cloned()
        .chain(["serve".to_owned()])
        .collect();
    for target in &args.target {
        let path: PathBuf = target.resolve_path(lookup)?;
        let changed = if install {
            mbr_mcp_install::install_at(&entry, &path)?
        } else {
            mbr_mcp_install::uninstall_at(&name, &path)?
        };
        writeln!(out, "{target}: {changed} {name} ({})", path.display())?;
    }
    Ok(())
}
