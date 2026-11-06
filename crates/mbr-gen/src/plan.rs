//! [`FilePlan`]: what a `new`, `sync` or `add` would write, and [`apply`] to write it.

use std::fmt;
use std::path::Path;

use crate::manifest::{Manifest, hash};
use crate::render::Rendered;
use crate::templates::Owner;
use crate::{Error, Result};

/// What happens to one file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// `new`: the file does not exist yet.
    Create,
    /// `new --force`: replaces an existing file.
    Overwrite,
    /// `sync`: on disk and in the templates, identical.
    Unchanged,
    /// `sync`: generator-owned, untouched since generation, templates changed. Written.
    Update,
    /// `sync`: generator-owned and edited locally. Left alone unless `--take`.
    Conflict,
    /// `sync`/`add`: newly rendered (a new template or capability). Written.
    New,
    /// `sync`: user-owned or unrecorded, and different from the render. Left alone unless `--take`.
    User,
    /// `add`: a user-owned `Cargo.toml` or `compose.yaml` merged in place (keys or services
    /// added, nothing removed). Written.
    Edit,
}

impl Action {
    /// The word printed in plans.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Overwrite => "overwrite",
            Self::Unchanged => "unchanged",
            Self::Update => "update",
            Self::Conflict => "conflict",
            Self::New => "new",
            Self::User => "user",
            Self::Edit => "edit",
        }
    }

    /// Whether [`apply`] writes the file (`take` adds conflicts).
    #[must_use]
    pub const fn writes(self) -> bool {
        matches!(
            self,
            Self::Create | Self::Overwrite | Self::Update | Self::New | Self::Edit
        )
    }
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One line of a plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedFile {
    /// Path relative to the project root.
    pub path: String,
    /// What happens.
    pub action: Action,
    /// Ownership.
    pub owner: Owner,
    /// Rendered size in bytes.
    pub size: usize,
}

impl fmt::Display for PlannedFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}  {}  {}",
            self.action.as_str(),
            self.path,
            human(self.size)
        )
    }
}

/// A full plan, sorted by path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FilePlan {
    /// Every rendered file.
    pub files: Vec<PlannedFile>,
}

impl FilePlan {
    /// Files with `action`.
    pub fn with_action(&self, action: Action) -> impl Iterator<Item = &PlannedFile> {
        self.files.iter().filter(move |f| f.action == action)
    }

    /// Whether anything would be written (`take` counts conflicts).
    #[must_use]
    pub fn has_writes(&self, take: &[String]) -> bool {
        self.files.iter().any(|f| should_write(f, take))
    }
}

impl fmt::Display for FilePlan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for file in &self.files {
            writeln!(f, "{file}")?;
        }
        Ok(())
    }
}

/// `512 B`, `1.2 KiB`, `3.4 MiB`.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn human(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// The plan for `mbr new` into `dir`.
///
/// # Errors
///
/// [`Error::NotEmpty`] when `dir` has entries other than `.git` and `force` is off.
pub fn plan_new(dir: &Path, rendered: &[Rendered], force: bool) -> Result<FilePlan> {
    let existing: Vec<String> = rendered
        .iter()
        .filter(|r| dir.join(&r.dest).exists())
        .map(|r| r.dest.clone())
        .collect();
    if !force && !is_empty_dir(dir)? {
        return Err(Error::NotEmpty {
            dir: dir.to_path_buf(),
            would_overwrite: existing,
        });
    }
    let files = rendered
        .iter()
        .map(|r| PlannedFile {
            path: r.dest.clone(),
            action: if existing.contains(&r.dest) {
                Action::Overwrite
            } else {
                Action::Create
            },
            owner: r.owner,
            size: r.bytes.len(),
        })
        .collect();
    Ok(FilePlan { files })
}

fn is_empty_dir(dir: &Path) -> Result<bool> {
    match std::fs::read_dir(dir) {
        Ok(entries) => {
            for e in entries {
                let e = e.map_err(|e| Error::io(dir, e))?;
                if e.file_name() != ".git" {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(true),
        Err(e) => Err(Error::io(dir, e)),
    }
}

fn should_write(f: &PlannedFile, take: &[String]) -> bool {
    f.action.writes()
        || (matches!(f.action, Action::Conflict | Action::User)
            && take.iter().any(|t| t == &f.path))
}

/// Write the files `plan` marks for writing (plus conflicts named in `take`), and record the
/// hash of every generator-owned file in `manifest`. The caller saves the manifest.
///
/// # Errors
///
/// [`Error::Io`] on the first write that fails.
pub fn apply(
    dir: &Path,
    plan: &FilePlan,
    rendered: &[Rendered],
    take: &[String],
    manifest: &mut Manifest,
) -> Result<Vec<String>> {
    let mut written = Vec::new();
    for file in &plan.files {
        let Some(r) = rendered.iter().find(|r| r.dest == file.path) else {
            continue;
        };
        if should_write(file, take) {
            write_atomic(&dir.join(&r.dest), &r.bytes)?;
            written.push(r.dest.clone());
        }
        if r.owner == Owner::Generator
            && (should_write(file, take) || file.action == Action::Unchanged)
        {
            manifest.files.insert(r.dest.clone(), hash(&r.bytes));
        }
    }
    Ok(written)
}

/// Write `bytes` to `path` via a sibling temp file and rename, creating parents. Keeps the
/// executable bit off; scripts are run through their interpreter.
///
/// # Errors
///
/// [`Error::Io`].
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| Error::io(parent, e))?;
    }
    let name = path
        .file_name()
        .map_or_else(|| "file".into(), |n| n.to_string_lossy().into_owned());
    let tmp = path.with_file_name(format!(".{name}.mbr-tmp"));
    std::fs::write(&tmp, bytes).map_err(|e| Error::io(&tmp, e))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        Error::io(path, e)
    })
}
