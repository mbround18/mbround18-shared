//! `mbr upgrade`: move the user-owned version pins, then let `mbr sync` move the rest.
//!
//! Edits `rust-version` and the `mbr-*` tag or version in the root `Cargo.toml` (`toml_edit`,
//! keeping comments and layout), `engines.node` and `packageManager` in `package.json` (by
//! replacing just those two strings, so the file's formatting is kept), and `mbr.toml`.
//! Generator-owned files (`Dockerfile`, CI, `rust-toolchain.toml`) follow on `mbr sync`.

use std::io::Write as _;
use std::path::Path;

use mbr_gen::plan::write_atomic;
use mbr_gen::{MBR_GIT_URL, Manifest, MbrSource};
use mbr_mcp_clap::{HandlerResult, Output};
use mbr_mcp_runner::SystemRunner;
use mbr_toolchain::SystemClock;
use serde_json::json;
use similar::TextDiff;
use toml_edit::{DocumentMut, Value};

use super::toolchain::resolve_versions;
use crate::cli::{ToolchainArgs, UpgradeArgs};
use crate::feeds::Feed;

/// One file's before and after.
struct Edit {
    path: &'static str,
    before: String,
    after: String,
}

pub(super) async fn run(args: UpgradeArgs, out: &mut Output) -> HandlerResult {
    let manifest = Manifest::load(&args.dir)?;
    let spec = manifest.spec()?;
    let web = spec.has(mbr_gen::Capability::Web);
    let toolchain = ToolchainArgs {
        prefer_lts: args.prefer_lts,
        strict: false,
        offline: args.offline,
    };
    let feed = Feed::new(args.offline)?;
    let resolved = resolve_versions(&toolchain, web, &SystemRunner, &feed, &SystemClock).await?;
    let versions = resolved.versions;
    let mbr = match &spec.mbr {
        MbrSource::Git { url, .. } if url == MBR_GIT_URL => MbrSource::default(),
        other => other.clone(),
    };

    let mut edits = Vec::new();
    if let Some(before) = read(&args.dir, "Cargo.toml")? {
        let after = cargo_toml(&before, &versions.rust.to_string(), &mbr)?;
        edits.push(Edit {
            path: "Cargo.toml",
            before,
            after,
        });
    }
    if let (Some(before), Some(node), Some(pnpm)) = (
        read(&args.dir, "package.json")?,
        &versions.node,
        &versions.pnpm,
    ) {
        let after = package_json(&before, node.major, &pnpm.to_string())?;
        edits.push(Edit {
            path: "package.json",
            before,
            after,
        });
    }
    let mut updated = manifest.clone();
    updated.versions = versions;
    updated.project.mbr_source = mbr.to_string();
    edits.push(Edit {
        path: "mbr.toml",
        before: manifest.to_toml()?,
        after: updated.to_toml()?,
    });
    edits.retain(|e| e.before != e.after);

    for e in &edits {
        let diff = TextDiff::from_lines(&e.before, &e.after);
        write!(
            out,
            "{}",
            diff.unified_diff()
                .context_radius(2)
                .header(&format!("a/{}", e.path), &format!("b/{}", e.path))
        )?;
    }
    for w in &resolved.warnings {
        writeln!(out, "warning: {w}")?;
    }
    if edits.is_empty() {
        writeln!(out, "already up to date")?;
    } else if args.apply {
        for e in &edits {
            write_atomic(&args.dir.join(e.path), e.after.as_bytes())?;
        }
        writeln!(out, "wrote {} file(s)", edits.len())?;
        writeln!(out, "next: mbr sync --apply")?;
    } else {
        writeln!(out, "{} file(s) to change (run with --apply)", edits.len())?;
    }
    out.set_structured(json!({
        "files": edits.iter().map(|e| e.path).collect::<Vec<_>>(),
        "warnings": resolved.warnings,
        "applied": args.apply && !edits.is_empty(),
    }));
    Ok(())
}

fn read(dir: &Path, path: &str) -> std::io::Result<Option<String>> {
    match std::fs::read_to_string(dir.join(path)) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Replace a string value in place, keeping its surrounding whitespace and comments.
fn set_str(value: &mut Value, new: &str) {
    if value.as_str() != Some(new) {
        let decor = value.decor().clone();
        *value = Value::from(new);
        *value.decor_mut() = decor;
    }
}

fn cargo_toml(text: &str, rust: &str, mbr: &MbrSource) -> Result<String, toml_edit::TomlError> {
    let mut doc: DocumentMut = text.parse()?;
    if let Some(v) = doc
        .get_mut("workspace")
        .and_then(|w| w.get_mut("package"))
        .and_then(|p| p.get_mut("rust-version"))
        .and_then(toml_edit::Item::as_value_mut)
    {
        set_str(v, rust);
    }
    let (key, new) = match mbr {
        MbrSource::Git { tag, .. } => ("tag", tag.as_str()),
        MbrSource::CratesIo => ("version", mbr_gen::MBR_VERSION),
        MbrSource::Path(_) => return Ok(doc.to_string()),
    };
    if let Some(deps) = doc
        .get_mut("workspace")
        .and_then(|w| w.get_mut("dependencies"))
        .and_then(toml_edit::Item::as_table_like_mut)
    {
        for (name, item) in deps.iter_mut() {
            if !name.get().starts_with("mbr-") {
                continue;
            }
            if let Some(v) = item
                .as_value_mut()
                .and_then(Value::as_inline_table_mut)
                .and_then(|t| t.get_mut(key))
            {
                set_str(v, new);
            }
        }
    }
    Ok(doc.to_string())
}

/// `engines.node` to `>=MAJOR` and `packageManager` to `pnpm@VERSION`, by replacing only the
/// current values' text.
fn package_json(text: &str, node_major: u64, pnpm: &str) -> Result<String, String> {
    let parsed: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("package.json: {e}"))?;
    let mut out = text.to_owned();
    let mut swap = |field: &str, current: Option<&str>, new: String| {
        if let Some(current) = current.filter(|c| *c != new) {
            let old = format!("\"{field}\": {}", serde_json::Value::from(current));
            let new = format!("\"{field}\": {}", serde_json::Value::from(new));
            out = out.replacen(&old, &new, 1);
        }
    };
    swap(
        "packageManager",
        parsed["packageManager"].as_str(),
        format!("pnpm@{pnpm}"),
    );
    swap(
        "node",
        parsed["engines"]["node"].as_str(),
        format!(">={node_major}"),
    );
    Ok(out)
}
