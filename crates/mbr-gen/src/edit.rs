//! `mbr add`: turn on a capability in an existing project without clobbering local edits.

use std::path::Path;

use toml_edit::{DocumentMut, Item, Table};

use crate::manifest::Manifest;
use crate::plan::{Action, FilePlan, PlannedFile};
use crate::render::{Rendered, render};
use crate::spec::{Capability, ProjectSpec};
use crate::sync::read;
use crate::templates::{Owner, TemplateSet};
use crate::{Error, Result};

/// What `add` would do. Pass `plan` and `rendered` to [`apply`](crate::apply), then save
/// `manifest`; for `--dry-run`, print `plan` and stop.
#[derive(Clone, Debug)]
pub struct Addition {
    /// The spec with the capability (and what it implies) turned on.
    pub spec: ProjectSpec,
    /// Only the files the capability changes; empty when it was already on.
    pub plan: FilePlan,
    /// The bytes to write for each planned path (merged bytes for `edit`).
    pub rendered: Vec<Rendered>,
    /// `mbr.toml` with the new `with`; `apply` adds the hashes.
    pub manifest: Manifest,
}

/// Plan turning on `cap` in the project at `dir`.
///
/// Every file whose render changes with `cap` is classified:
///
/// - missing on disk: `new`;
/// - on disk as `mbr` last rendered it (whoever owns it): `update` (generator) or `edit` (user),
///   replaced by the new render;
/// - a locally edited `Cargo.toml`: `edit`, merged with `toml_edit`. Keys the new render adds are
///   inserted; a value is replaced only where the disk still has the old render's value.
///   Comments, order and unrelated keys are kept;
/// - a locally edited `compose.yaml`: `edit`, with missing `services` and `volumes` entries
///   appended;
/// - any other locally edited file: `conflict` (generator-owned) or `user`, left alone.
///
/// # Errors
///
/// [`Error::Incompatible`] when the kind does not accept `cap`, [`Error::Manifest`] when
/// `mbr.toml` no longer describes a valid spec, [`Error::Io`] or [`Error::Template`].
pub fn add(
    dir: &Path,
    manifest: &Manifest,
    cap: Capability,
    set: &TemplateSet,
) -> Result<Addition> {
    let old_spec = manifest.spec()?;
    let mut manifest = manifest.clone();
    if old_spec.has(cap) {
        return Ok(Addition {
            spec: old_spec,
            plan: FilePlan::default(),
            rendered: Vec::new(),
            manifest,
        });
    }
    let mut spec = old_spec.clone();
    spec.with.insert(cap);
    let spec = spec.validate()?;
    let old = render(set, &old_spec)?;
    let new = render(set, &spec)?;

    let mut files = Vec::new();
    let mut rendered = Vec::new();
    for r in new {
        let before = old.iter().find(|o| o.dest == r.dest);
        if before.is_some_and(|o| o.bytes == r.bytes) {
            continue;
        }
        let (action, bytes) = match read(&dir.join(&r.dest))? {
            None => (Action::New, r.bytes.clone()),
            Some(disk) if disk == r.bytes => (Action::Unchanged, r.bytes.clone()),
            Some(disk) if before.is_some_and(|o| o.bytes == disk) => match r.owner {
                Owner::Generator => (Action::Update, r.bytes.clone()),
                Owner::User => (Action::Edit, r.bytes.clone()),
            },
            Some(disk) if r.dest.ends_with("Cargo.toml") => {
                let merged = merge_toml(&r.dest, &disk, before.map(|o| &o.bytes[..]), &r.bytes)?;
                (edit_or_unchanged(&disk, &merged), merged)
            }
            Some(disk) if r.dest == "compose.yaml" => {
                let merged = merge_compose(&text(&r.dest, &disk)?, &text(&r.dest, &r.bytes)?);
                (
                    edit_or_unchanged(&disk, merged.as_bytes()),
                    merged.into_bytes(),
                )
            }
            Some(_) => match r.owner {
                Owner::Generator => (Action::Conflict, r.bytes.clone()),
                Owner::User => (Action::User, r.bytes.clone()),
            },
        };
        files.push(PlannedFile {
            path: r.dest.clone(),
            action,
            owner: r.owner,
            size: bytes.len(),
        });
        rendered.push(Rendered { bytes, ..r });
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    manifest.project.with.clone_from(&spec.with);
    Ok(Addition {
        spec,
        plan: FilePlan { files },
        rendered,
        manifest,
    })
}

fn edit_or_unchanged(disk: &[u8], merged: &[u8]) -> Action {
    if disk == merged {
        Action::Unchanged
    } else {
        Action::Edit
    }
}

fn text(path: &str, bytes: &[u8]) -> Result<String> {
    String::from_utf8(bytes.to_vec()).map_err(|e| Error::Template {
        path: path.into(),
        reason: e.to_string(),
    })
}

fn parse(path: &str, bytes: &[u8]) -> Result<DocumentMut> {
    text(path, bytes)?
        .parse()
        .map_err(|e: toml_edit::TomlError| Error::Template {
            path: path.into(),
            reason: e.to_string(),
        })
}

/// Merge `new` into `disk`, using `old` (the previous render) to tell untouched values from
/// local edits.
fn merge_toml(path: &str, disk: &[u8], old: Option<&[u8]>, new: &[u8]) -> Result<Vec<u8>> {
    let mut doc = parse(path, disk)?;
    let old = old.map(|o| parse(path, o)).transpose()?;
    let new = parse(path, new)?;
    merge_table(
        doc.as_table_mut(),
        old.as_ref().map(DocumentMut::as_table),
        new.as_table(),
    );
    Ok(doc.to_string().into_bytes())
}

fn merge_table(disk: &mut Table, old: Option<&Table>, new: &Table) {
    for (key, item) in new {
        let before = old.and_then(|o| o.get(key));
        match disk.get_mut(key) {
            None => {
                disk.insert(key, unpositioned(item.clone()));
            }
            Some(Item::Table(d)) => {
                if let Item::Table(n) = item {
                    merge_table(d, before.and_then(Item::as_table), n);
                }
            }
            Some(d) => {
                if before.is_some_and(|b| same(b, d)) && !same(item, d) {
                    *d = item.clone();
                }
            }
        }
    }
}

fn unpositioned(mut item: Item) -> Item {
    if let Item::Table(t) = &mut item {
        t.set_position(None);
        for (_, child) in t.iter_mut() {
            let owned = std::mem::take(child);
            *child = unpositioned(owned);
        }
    }
    item
}

fn same(a: &Item, b: &Item) -> bool {
    match (a.as_value(), b.as_value()) {
        (Some(a), Some(b)) => bare(a) == bare(b),
        _ => a.to_string().trim() == b.to_string().trim(),
    }
}

fn bare(v: &toml_edit::Value) -> String {
    let mut v = v.clone();
    v.decor_mut().clear();
    v.to_string()
}

/// Append the `services` and `volumes` entries of `new` that `disk` lacks. Entries are the
/// two-space-indented keys under each top-level section; everything else in `disk` is kept.
fn merge_compose(disk: &str, new: &str) -> String {
    let mut out = disk.to_owned();
    for section in ["services", "volumes"] {
        let have: Vec<String> = entries(&out, section).into_iter().map(|(n, _)| n).collect();
        let missing: String = entries(new, section)
            .into_iter()
            .filter(|(n, _)| !have.contains(n))
            .map(|(_, block)| block)
            .collect();
        if missing.is_empty() {
            continue;
        }
        out = section_end(&out, section).map_or_else(
            || {
                let sep = if out.ends_with("\n\n") || out.is_empty() {
                    ""
                } else if out.ends_with('\n') {
                    "\n"
                } else {
                    "\n\n"
                };
                format!("{out}{sep}{section}:\n{missing}")
            },
            |at| format!("{}{missing}{}", &out[..at], &out[at..]),
        );
    }
    out
}

fn is_top_level(line: &str) -> bool {
    !line.is_empty() && !line.starts_with([' ', '\t', '#'])
}

/// `(name, block)` for each entry of a top-level `section`, blocks ending in a newline and
/// without trailing blank lines.
fn entries(text: &str, section: &str) -> Vec<(String, String)> {
    let header = format!("{section}:");
    let mut out: Vec<(String, String)> = Vec::new();
    let mut inside = false;
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end();
        if is_top_level(bare) {
            inside = bare == header;
            continue;
        }
        if !inside {
            continue;
        }
        let entry = bare
            .strip_prefix("  ")
            .filter(|r| !r.starts_with([' ', '#']));
        if let Some(name) = entry.and_then(|r| r.strip_suffix(':')) {
            out.push((name.to_owned(), String::new()));
        }
        if let Some((_, block)) = out.last_mut() {
            block.push_str(line);
            if !line.ends_with('\n') {
                block.push('\n');
            }
        }
    }
    for (_, block) in &mut out {
        let kept = block.trim_end_matches(['\n', ' ']).len();
        block.truncate(kept);
        block.push('\n');
    }
    out
}

/// Byte offset just past the last non-blank line of top-level `section`.
fn section_end(text: &str, section: &str) -> Option<usize> {
    let header = format!("{section}:");
    let mut offset = 0;
    let mut inside = false;
    let mut end = None;
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end();
        if is_top_level(bare) {
            inside = bare == header;
            if inside {
                end = Some(offset + line.len());
            }
        } else if inside && !bare.trim().is_empty() {
            end = Some(offset + line.len());
        }
        offset += line.len();
    }
    end
}
