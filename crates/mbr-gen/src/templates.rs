//! [`TemplateSet`]: `templates/set.toml` plus the files it lists, embedded or from a directory.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use include_dir::{Dir, include_dir};
use serde::{Deserialize, Serialize};

use crate::{Error, Result};

static EMBEDDED: Dir<'static> = include_dir!("$CARGO_MANIFEST_DIR/templates");

/// Who owns a generated file after the first render.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Owner {
    /// `mbr sync` keeps it in step with the templates (hash recorded in `mbr.toml`).
    #[default]
    Generator,
    /// Written once; `sync` leaves it alone unless `--take` names it.
    User,
}

/// One `[[file]]` entry of `set.toml`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateFile {
    /// Path under the set root. A `.j2` suffix renders with minijinja; anything else is copied
    /// byte for byte. A trailing `/` takes every file under that directory.
    pub src: String,
    /// Destination (a minijinja template). Defaults to `src` minus its first component and any
    /// `.j2` suffix; for a directory, the prefix the files are placed under.
    #[serde(default)]
    pub dest: Option<String>,
    /// A minijinja expression; the file is skipped when it is false.
    #[serde(default)]
    pub when: Option<String>,
    /// Ownership after the first render.
    #[serde(default)]
    pub owner: Owner,
    /// Literal placeholder → minijinja template, applied to verbatim files. Lets a file stay a
    /// byte-for-byte copy of the repo's `templates/` while naming the project.
    #[serde(default)]
    pub replace: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetFile {
    set: SetHeader,
    #[serde(default)]
    file: Vec<TemplateFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetHeader {
    revision: u32,
}

/// Where template bytes come from.
#[derive(Clone, Debug)]
pub enum Source {
    /// Compiled into the binary.
    Embedded,
    /// A directory on disk (`--templates DIR`).
    Dir(PathBuf),
}

/// A parsed template set.
#[derive(Clone, Debug)]
pub struct TemplateSet {
    /// Bumped whenever the rendered output changes; recorded in `mbr.toml`.
    pub revision: u32,
    /// Entries in `set.toml` order, directories expanded.
    pub files: Vec<TemplateFile>,
    /// Where the bytes come from.
    pub source: Source,
}

impl TemplateSet {
    /// The set compiled into this crate.
    ///
    /// # Errors
    ///
    /// [`Error::Template`] when `set.toml` is malformed or names a missing file.
    pub fn embedded() -> Result<Self> {
        Self::load(Source::Embedded)
    }

    /// A set from `dir` (`dir/set.toml`).
    ///
    /// # Errors
    ///
    /// [`Error::Template`] or [`Error::Io`].
    pub fn from_dir(dir: impl Into<PathBuf>) -> Result<Self> {
        Self::load(Source::Dir(dir.into()))
    }

    fn load(source: Source) -> Result<Self> {
        let raw = read(&source, "set.toml")?;
        let text = String::from_utf8(raw).map_err(|e| Error::template("set.toml", e))?;
        let parsed: SetFile = toml::from_str(&text).map_err(|e| Error::template("set.toml", e))?;
        let mut files = Vec::new();
        for entry in parsed.file {
            if let Some(prefix) = entry.src.strip_suffix('/') {
                let dest_prefix = entry
                    .dest
                    .clone()
                    .unwrap_or_else(|| strip_group(prefix).to_owned());
                let found = list(&source, prefix)?;
                if found.is_empty() {
                    return Err(Error::template(&entry.src, "directory has no files"));
                }
                for path in found {
                    let rel = path[prefix.len()..].trim_start_matches('/');
                    let rel = rel.strip_suffix(".j2").unwrap_or(rel);
                    let dest = if dest_prefix.is_empty() {
                        rel.to_owned()
                    } else {
                        format!("{}/{rel}", dest_prefix.trim_end_matches('/'))
                    };
                    files.push(TemplateFile {
                        src: path,
                        dest: Some(dest),
                        ..entry.clone()
                    });
                }
            } else {
                if read(&source, &entry.src).is_err() {
                    return Err(Error::template(
                        &entry.src,
                        "listed in set.toml but missing",
                    ));
                }
                files.push(entry);
            }
        }
        Ok(Self {
            revision: parsed.set.revision,
            files,
            source,
        })
    }

    /// The bytes of `src`.
    ///
    /// # Errors
    ///
    /// [`Error::Template`] when it does not exist.
    pub fn read(&self, src: &str) -> Result<Vec<u8>> {
        read(&self.source, src)
    }
}

impl TemplateFile {
    /// The destination template: `dest`, or `src` minus its group directory and `.j2`.
    #[must_use]
    pub fn dest_template(&self) -> String {
        self.dest.clone().unwrap_or_else(|| {
            let rest = strip_group(&self.src);
            rest.strip_suffix(".j2").unwrap_or(rest).to_owned()
        })
    }

    /// Whether the file is rendered (`.j2`) rather than copied.
    #[must_use]
    pub fn is_template(&self) -> bool {
        Path::new(&self.src).extension().is_some_and(|e| e == "j2")
    }
}

fn strip_group(src: &str) -> &str {
    src.split_once('/').map_or(src, |(_, rest)| rest)
}

fn read(source: &Source, src: &str) -> Result<Vec<u8>> {
    match source {
        Source::Embedded => EMBEDDED
            .get_file(src)
            .map(|f| f.contents().to_vec())
            .ok_or_else(|| Error::template(src, "not in the embedded set")),
        Source::Dir(dir) => {
            let path = dir.join(src);
            std::fs::read(&path).map_err(|e| Error::io(path, e))
        }
    }
}

/// Every file under `prefix`, as `/`-separated paths relative to the set root, sorted.
fn list(source: &Source, prefix: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    match source {
        Source::Embedded => {
            if let Some(dir) = EMBEDDED.get_dir(prefix) {
                walk_embedded(dir, &mut out);
            }
        }
        Source::Dir(root) => walk_fs(root, &root.join(prefix), &mut out)?,
    }
    out.sort();
    Ok(out)
}

fn walk_embedded(dir: &Dir<'_>, out: &mut Vec<String>) {
    for f in dir.files() {
        out.push(f.path().to_string_lossy().replace('\\', "/"));
    }
    for d in dir.dirs() {
        walk_embedded(d, out);
    }
}

fn walk_fs(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<()> {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(Error::io(dir, e)),
    };
    for entry in entries {
        let entry = entry.map_err(|e| Error::io(dir, e))?;
        let path = entry.path();
        if path.is_dir() {
            walk_fs(root, &path, out)?;
        } else if let Ok(rel) = path.strip_prefix(root) {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}
