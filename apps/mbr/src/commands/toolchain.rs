//! Resolving the versions a project targets: the system's, unless `--prefer-lts` moves it.

use mbr_gen::Versions;
use mbr_mcp_runner::CommandRunner;
use mbr_toolchain::{Clock, ReleaseFeed, ResolveOptions, Tool, Version, detect, resolve};

use crate::cli::ToolchainArgs;

/// Chosen versions plus the warnings to print.
pub(crate) struct Resolved {
    pub(crate) versions: Versions,
    pub(crate) warnings: Vec<String>,
}

/// Detect and resolve Rust, plus Node and pnpm when `web` is on.
///
/// # Errors
///
/// `mbr_toolchain::Error::Strict` (exit 3) or `Missing`, or a feed error.
pub(crate) async fn resolve_versions(
    args: &ToolchainArgs,
    web: bool,
    runner: &impl CommandRunner,
    feed: &impl ReleaseFeed,
    clock: &impl Clock,
) -> mbr_toolchain::Result<Resolved> {
    let opts = ResolveOptions {
        prefer_lts: args.prefer_lts,
        strict: args.strict,
        ..ResolveOptions::default()
    };
    let today = clock.today();
    let mut warnings = Vec::new();
    let mut one = async |tool: Tool| -> mbr_toolchain::Result<Version> {
        let detected = detect(tool, runner).await;
        let choice = resolve(&detected, &feed.releases(tool).await?, opts, today)?;
        warnings.extend(choice.warnings);
        Ok(choice.version)
    };
    let rust = one(Tool::Rustc).await?;
    let (node, pnpm) = if web {
        (Some(one(Tool::Node).await?), Some(one(Tool::Pnpm).await?))
    } else {
        (None, None)
    };
    Ok(Resolved {
        versions: Versions { rust, node, pnpm },
        warnings,
    })
}
