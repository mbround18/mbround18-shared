//! `mbr sync`: classify every rendered file against the disk and the hashes in `mbr.toml`.

use std::path::Path;

use crate::manifest::{Manifest, hash};
use crate::plan::{Action, FilePlan, PlannedFile};
use crate::render::Rendered;
use crate::templates::Owner;
use crate::{Error, Result};

/// Classify `rendered` against `dir` and `manifest` (data-model "State transitions"):
///
/// | | render == disk | render != disk |
/// |---|---|---|
/// | recorded == disk | unchanged | update |
/// | recorded != disk | unchanged (record refreshed by [`apply`](crate::apply)) | conflict |
/// | not recorded | unchanged | user |
/// | missing on disk | — | new |
///
/// User-owned files are never recorded, so they are `unchanged` or `user`. A file that is
/// missing on disk is `new` whatever its owner, so a user-owned file deleted on purpose comes
/// back with `--apply`.
///
/// # Errors
///
/// [`Error::Io`] when a file exists but cannot be read.
pub fn plan_sync(dir: &Path, manifest: &Manifest, rendered: &[Rendered]) -> Result<FilePlan> {
    let mut files = Vec::with_capacity(rendered.len());
    for r in rendered {
        let action = match read(&dir.join(&r.dest))? {
            None => Action::New,
            Some(disk) if disk == r.bytes => Action::Unchanged,
            Some(disk) => match (r.owner, manifest.files.get(&r.dest)) {
                (Owner::Generator, Some(recorded)) if *recorded == hash(&disk) => Action::Update,
                (Owner::Generator, Some(_)) => Action::Conflict,
                _ => Action::User,
            },
        };
        files.push(PlannedFile {
            path: r.dest.clone(),
            action,
            owner: r.owner,
            size: r.bytes.len(),
        });
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(FilePlan { files })
}

impl FilePlan {
    /// Files `apply` would write without `--take`, plus conflicts: what `sync` counts as
    /// changes. `user` files are listed but not counted.
    #[must_use]
    pub fn changes(&self) -> usize {
        self.files
            .iter()
            .filter(|f| matches!(f.action, Action::Update | Action::New | Action::Conflict))
            .count()
    }
}

/// `sync --adopt`: record what is on disk as `mbr`'s own.
///
/// Returns a copy of `manifest` whose `[files]` holds the current disk hash of every
/// generator-owned file in `rendered` that exists. Local edits become the baseline, so the next
/// `sync` reports them as `update` rather than `conflict`. Writes nothing; the caller saves.
///
/// # Errors
///
/// [`Error::Io`] when a file exists but cannot be read.
pub fn adopt(dir: &Path, manifest: &Manifest, rendered: &[Rendered]) -> Result<Manifest> {
    let mut adopted = manifest.clone();
    adopted.files.clear();
    for r in rendered.iter().filter(|r| r.owner == Owner::Generator) {
        if let Some(disk) = read(&dir.join(&r.dest))? {
            adopted.files.insert(r.dest.clone(), hash(&disk));
        }
    }
    Ok(adopted)
}

pub(crate) fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error::io(path, e)),
    }
}
