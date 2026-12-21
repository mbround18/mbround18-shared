//! Discovery of adoptable workspace members and rendering of `llms.txt` / `llms-full.txt`.
//!
//! Rendering rules: `specs/001-workspace-foundation/data-model.md`.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use cargo_metadata::MetadataCommand;

use crate::fragment::Fragment;

const INDEX_FILE: &str = "llms.txt";
const FULL_FILE: &str = "llms-full.txt";

/// Which group of the index a member renders under.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    /// A Rust library crate under `crates/`.
    Crate,
    /// A TypeScript package under `packages/`.
    Package,
    /// A binary under `apps/` that ships a fragment as reference wiring.
    App,
}

/// One adoptable unit.
#[derive(Debug, Clone)]
pub(crate) struct Member {
    /// Crate or package name.
    pub(crate) name: String,
    /// Group in the index.
    pub(crate) kind: Kind,
    /// Manifest directory relative to the workspace root, with `/` separators.
    pub(crate) rel_dir: String,
    /// Version from the manifest.
    pub(crate) version: String,
    /// Cargo features excluding `default` (crates only).
    pub(crate) features: Vec<String>,
    /// Parsed fragment.
    pub(crate) fragment: Fragment,
}

/// Generated output: `(llms.txt, llms-full.txt)`.
pub(crate) struct Rendered {
    /// Contents of `llms.txt`.
    pub(crate) index: String,
    /// Contents of `llms-full.txt`.
    pub(crate) full: String,
}

/// Entry point for `xtask llms`.
///
/// # Errors
/// Fails on an invalid or missing fragment, or (with `check`) on drift.
pub(crate) fn run(root: &Path, check: bool) -> Result<()> {
    let members = discover(root)?;
    let rendered = render(&members);
    if check {
        verify(root, &rendered)
    } else {
        fs::write(root.join(INDEX_FILE), &rendered.index)?;
        fs::write(root.join(FULL_FILE), &rendered.full)?;
        Ok(())
    }
}

fn verify(root: &Path, rendered: &Rendered) -> Result<()> {
    let mut stale = Vec::new();
    for (file, want) in [(INDEX_FILE, &rendered.index), (FULL_FILE, &rendered.full)] {
        let have = fs::read_to_string(root.join(file)).unwrap_or_default();
        if &have != want {
            eprintln!("{file} is stale:");
            eprint!(
                "{}",
                similar::TextDiff::from_lines(&have, want)
                    .unified_diff()
                    .header(file, "generated")
            );
            stale.push(file);
        }
    }
    if stale.is_empty() {
        Ok(())
    } else {
        bail!(
            "{} out of date; run `make llms` and commit the result",
            stale.join(" and ")
        )
    }
}

/// Every adoptable member, sorted by `(kind, name)`.
///
/// # Errors
/// Fails when a publishable member has no valid fragment.
pub(crate) fn discover(root: &Path) -> Result<Vec<Member>> {
    let mut members = discover_crates(root)?;
    members.extend(discover_packages(root, "packages", Kind::Package)?);
    // pnpm apps (no Cargo.toml) opt in with a fragment, like Cargo apps.
    members.extend(discover_packages(root, "apps", Kind::App)?);
    members.sort_by(|a, b| (a.kind, &a.name).cmp(&(b.kind, &b.name)));
    Ok(members)
}

fn discover_crates(root: &Path) -> Result<Vec<Member>> {
    let metadata = MetadataCommand::new()
        .manifest_path(root.join("Cargo.toml"))
        .no_deps()
        .exec()
        .context("cargo metadata")?;
    let mut out = Vec::new();
    for pkg in metadata.workspace_packages() {
        let dir = pkg
            .manifest_path
            .parent()
            .context("manifest has no parent")?;
        let rel_dir = relative(root, dir.as_std_path())?;
        let unpublished = pkg.publish.as_ref().is_some_and(Vec::is_empty);
        let kind = if rel_dir.starts_with("apps/") {
            Kind::App
        } else {
            Kind::Crate
        };
        let fragment_path = dir.join("llms.md");
        match kind {
            // Apps are included only when they opt in with a fragment.
            Kind::App if !fragment_path.exists() => continue,
            Kind::Crate if unpublished => continue,
            _ => {}
        }
        let mut features: Vec<String> = pkg
            .features
            .keys()
            .filter(|f| *f != "default")
            .cloned()
            .collect();
        features.sort();
        let fragment = load_fragment(&pkg.name, fragment_path.as_std_path())?;
        warn_unmentioned_features(&pkg.name, &features, &fragment);
        out.push(Member {
            name: pkg.name.to_string(),
            kind,
            rel_dir,
            version: pkg.version.to_string(),
            features,
            fragment,
        });
    }
    Ok(out)
}

/// `package.json` members with an `llms.md` under `root/<group>`; directories that are also
/// Cargo packages are left to [`discover_crates`].
fn discover_packages(root: &Path, group: &str, kind: Kind) -> Result<Vec<Member>> {
    let packages_dir = root.join(group);
    let Ok(entries) = fs::read_dir(&packages_dir) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for entry in entries {
        let dir = entry?.path();
        let manifest = dir.join("package.json");
        let fragment_path = dir.join("llms.md");
        if !manifest.exists() || !fragment_path.exists() || dir.join("Cargo.toml").exists() {
            continue;
        }
        let json: serde_json::Value = serde_json::from_str(&fs::read_to_string(&manifest)?)
            .with_context(|| format!("parse {}", manifest.display()))?;
        let name = json["name"]
            .as_str()
            .context("package.json has no name")?
            .to_owned();
        let version = json["version"].as_str().unwrap_or("0.0.0").to_owned();
        let fragment = load_fragment(&name, &fragment_path)?;
        out.push(Member {
            name,
            kind,
            rel_dir: relative(root, &dir)?,
            version,
            features: Vec::new(),
            fragment,
        });
    }
    Ok(out)
}

fn load_fragment(name: &str, path: &Path) -> Result<Fragment> {
    let text = fs::read_to_string(path)
        .with_context(|| format!("{name}: missing fragment {}", path.display()))?;
    Fragment::parse(&text).with_context(|| format!("{name}: invalid {}", path.display()))
}

fn warn_unmentioned_features(name: &str, features: &[String], fragment: &Fragment) {
    let section = fragment.section("Features").unwrap_or_default();
    for feature in features {
        if !section.contains(&format!("`{feature}`")) {
            eprintln!(
                "warning: {name}: cargo feature `{feature}` is not mentioned under `## Features`"
            );
        }
    }
}

fn relative(root: &Path, dir: &Path) -> Result<String> {
    let root = root.canonicalize()?;
    let dir = dir.canonicalize()?;
    let rel: PathBuf = dir
        .strip_prefix(&root)
        .with_context(|| format!("{} not under {}", dir.display(), root.display()))?
        .to_path_buf();
    Ok(rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/"))
}

/// Render both files. Pure: output depends only on `members`.
#[must_use]
pub(crate) fn render(members: &[Member]) -> Rendered {
    Rendered {
        index: render_index(members),
        full: render_full(members),
    }
}

/// The llms.txt top section (llmstxt.org v2.1): title, summary, base URL, then details.
const HEADER: &str = "\
# mbround18-shared

> Shared Rust crates (`mbr-*`) and TypeScript packages (`@mbround18/*`) for mbround18 services: \
config, errors, health, telemetry, auth, storage, events, GraphQL, MCP and more. Every crate is an \
agnostic core with a trait per external dependency, adapters behind cargo features (none on by \
default) and an in-memory adapter for tests. Depend on a release tag, never a branch: \
`mbr-config = { git = \"https://github.com/mbround18/mbround18-shared\", tag = \"vX.Y.Z\" }`; \
TypeScript packages install as `github:mbround18/mbround18-shared#vX.Y.Z&path:packages/<name>`.

Base URL: https://raw.githubusercontent.com/mbround18/mbround18-shared/main/

Each linked `llms.md` has the same sections: Purpose, When not to use, Features, Environment, \
Wiring example and Test adapter. Read \"When not to use\" before picking a crate. Guides for \
whole tasks are under `docs/guides/`.
";

fn render_index(members: &[Member]) -> String {
    let mut out = String::from(HEADER);
    for (kind, title) in [
        (Kind::Crate, "Crates"),
        (Kind::Package, "Packages"),
        (Kind::App, "Apps (reference wiring)"),
    ] {
        let group: Vec<&Member> = members.iter().filter(|m| m.kind == kind).collect();
        if group.is_empty() {
            continue;
        }
        out.push_str("\n## ");
        out.push_str(title);
        out.push('\n');
        for m in group {
            let _ = write!(
                out,
                "- [{}]({}/llms.md): {}",
                m.name,
                m.rel_dir,
                m.fragment.one_liner()
            );
            if !m.features.is_empty() {
                let list = m
                    .features
                    .iter()
                    .map(|f| format!("`{f}`"))
                    .collect::<Vec<_>>()
                    .join(", ");
                let _ = write!(out, " Features: {list}.");
            }
            out.push('\n');
        }
    }
    out.push_str("\n## Full reference\n- [llms-full.txt](llms-full.txt)\n");
    out
}

fn render_full(members: &[Member]) -> String {
    let mut out = String::from("# mbround18-shared — full reference\n");
    for m in members {
        let _ = write!(
            out,
            "
## {} ({})

",
            m.name, m.version
        );
        out.push_str(&m.fragment.demoted());
    }
    out
}
