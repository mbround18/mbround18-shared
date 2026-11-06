//! `mbr add`: turn on a capability in an existing project.

use std::io::Write as _;

use mbr_gen::{Action, Capability, Manifest, TemplateSet, apply};
use mbr_mcp_clap::{HandlerResult, Output};
use mbr_mcp_runner::SystemRunner;
use mbr_toolchain::SystemClock;
use serde_json::json;

use super::toolchain::resolve_versions;
use crate::cli::{AddArgs, ToolchainArgs};
use crate::feeds::Feed;

pub(super) async fn run(args: AddArgs, out: &mut Output) -> HandlerResult {
    let mut manifest = Manifest::load(&args.dir)?;
    let warnings = if args.capability == Capability::Web && manifest.versions.node.is_none() {
        let toolchain = ToolchainArgs {
            prefer_lts: false,
            strict: false,
            offline: args.offline,
        };
        let feed = Feed::new(args.offline)?;
        let resolved =
            resolve_versions(&toolchain, true, &SystemRunner, &feed, &SystemClock).await?;
        manifest.versions.node = resolved.versions.node;
        manifest.versions.pnpm = resolved.versions.pnpm;
        resolved.warnings
    } else {
        Vec::new()
    };
    let set = TemplateSet::embedded()?;
    let addition = mbr_gen::add(&args.dir, &manifest, args.capability, &set)?;
    let cap = args.capability.as_str();

    if addition.plan.files.is_empty() {
        writeln!(out, "{cap} is already on; nothing to do")?;
    }
    write!(out, "{}", addition.plan)?;
    for w in &warnings {
        writeln!(out, "warning: {w}")?;
    }
    let kept: Vec<_> = addition
        .plan
        .files
        .iter()
        .filter(|f| matches!(f.action, Action::Conflict | Action::User))
        .map(|f| f.path.clone())
        .collect();
    if args.dry_run {
        writeln!(out, "dry run: nothing written")?;
    } else if !addition.plan.files.is_empty() {
        let mut manifest = addition.manifest;
        apply(
            &args.dir,
            &addition.plan,
            &addition.rendered,
            &[],
            &mut manifest,
        )?;
        manifest.save(&args.dir)?;
    }
    for path in &kept {
        writeln!(
            out,
            "kept {path}: edited locally; merge the {cap} parts by hand or `mbr sync --apply --take {path}`"
        )?;
    }
    out.set_structured(json!({
        "files": addition.plan.files.iter().map(|f| json!({
            "path": f.path, "action": f.action.as_str(), "size": f.size,
        })).collect::<Vec<_>>(),
        "warnings": warnings,
    }));
    Ok(())
}
