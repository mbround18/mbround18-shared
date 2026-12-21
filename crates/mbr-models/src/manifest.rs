//! [`Manifest`]: what an entry is, where it comes from, and what each file must hash to.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{ModelsError, Result};

/// One entry in the store: a model, a derived file set, an adapter or an asset.
///
/// Written as TOML (`[[file]]` tables for the files). Fields are public; build one with
/// `..Default::default()` and call [`validate`](Self::validate), or read one with
/// [`from_toml`](Self::from_toml), which validates.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// A short name, unique in a catalogue: `[a-z0-9][a-z0-9._-]{0,63}`.
    pub name: String,
    /// What the entry is.
    pub kind: Kind,
    /// The pinned commit (40 hex). For entries without a Hugging Face source it is derived
    /// from the file list ([`local_revision`](Self::local_revision)) and may be left empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub revision: String,
    /// The branch the revision was pinned from; written to `refs/<branch>` if that is absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// SPDX id or the publisher's licence name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    /// Where the files come from.
    pub source: Source,
    /// For [`Kind::Derived`]: what it was made from and by what.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub derived: Option<Derived>,
    /// For [`Kind::Adapter`]: what it fits and its defaults.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter: Option<Adapter>,
    /// The files, at least one.
    #[serde(rename = "file", default)]
    pub files: Vec<ModelFile>,
}

/// What an entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum Kind {
    /// Published model files.
    #[default]
    Model,
    /// A conversion of other entries' files (a bf16 copy, say).
    Derived,
    /// A `LoRA` or similar, fitted to a base model.
    Adapter,
    /// A small pinned file such as a font.
    Asset,
}

impl Kind {
    /// The lowercase name, as in TOML.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Derived => "derived",
            Self::Adapter => "adapter",
            Self::Asset => "asset",
        }
    }
}

/// Where an entry's files come from.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
#[non_exhaustive]
pub enum Source {
    /// A Hugging Face repository, `org/name`.
    Huggingface {
        /// `org/name`.
        repo: String,
    },
    /// Each file has its own `https` URL.
    Url,
    /// Files come from import or a converter, never from the network.
    #[default]
    Local,
}

/// One file of an entry.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelFile {
    /// `/`-separated path in the entry, with no `..`, leading `/` or empty segment.
    pub path: String,
    /// Bytes.
    pub size: u64,
    /// The content's SHA-256, 64 lowercase hex.
    pub sha256: String,
    /// The blob name for Hugging Face entries (SHA-256 for LFS files, git SHA-1 otherwise);
    /// defaults to `sha256`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    /// For [`Source::Url`] entries: where to fetch it (`https`, or `http` to this machine).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

impl ModelFile {
    /// A file with no `etag` or `url`.
    #[must_use]
    pub fn new(path: impl Into<String>, size: u64, sha256: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            size,
            sha256: sha256.into(),
            etag: None,
            url: None,
        }
    }

    /// The blob's name in `blobs/`.
    #[must_use]
    pub fn blob_name(&self) -> &str {
        self.etag.as_deref().unwrap_or(&self.sha256)
    }
}

/// What a derived entry was made from, and by what.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Derived {
    /// The SHA-256 of each source file.
    pub from: Vec<String>,
    /// The converter that made it.
    pub converter: Converter,
}

/// A converter's name and version, e.g. `mbr-imagegen/bf16`, `1`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Converter {
    /// Who made it.
    pub name: String,
    /// Which version of it.
    pub version: String,
}

impl Converter {
    /// A converter by name and version.
    #[must_use]
    pub fn new(name: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            version: version.into(),
        }
    }
}

/// What an adapter fits, and its defaults.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Adapter {
    /// The base model it fits: a repository or the architecture its metadata names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// The base model's revision, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_revision: Option<String>,
    /// Default weight, 0.0–2.0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strength: Option<f32>,
    /// Trigger words, possibly none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub triggers: Vec<String>,
}

impl Manifest {
    /// Reads and validates a manifest; an empty `revision` on a non-Hugging Face entry is
    /// filled in from its files.
    ///
    /// # Errors
    /// [`ModelsError::BadManifest`] for TOML errors and broken rules.
    pub fn from_toml(text: &str) -> Result<Self> {
        let mut m: Self = toml::from_str(text).map_err(|e| ModelsError::bad(e.to_string()))?;
        m.fill_revision();
        m.validate()?;
        Ok(m)
    }

    /// The manifest as TOML.
    ///
    /// # Errors
    /// [`ModelsError::BadManifest`] if it can't be written (it always can when valid).
    pub fn to_toml(&self) -> Result<String> {
        toml::to_string(self).map_err(|e| ModelsError::bad(e.to_string()))
    }

    /// The revision of a non-Hugging Face entry: the first 40 hex digits of the SHA-256 of
    /// its sorted `path`, `size` and `sha256` lines.
    #[must_use]
    pub fn local_revision(files: &[ModelFile]) -> String {
        let mut lines: Vec<String> = files
            .iter()
            .map(|f| format!("{}\0{}\0{}\n", f.path, f.size, f.sha256))
            .collect();
        lines.sort();
        let digest = Sha256::digest(lines.concat().as_bytes());
        hex::encode(digest)[..40].to_owned()
    }

    /// Sets `revision` from the files when the entry has no Hugging Face source.
    pub fn fill_revision(&mut self) {
        if !matches!(self.source, Source::Huggingface { .. }) {
            self.revision = Self::local_revision(&self.files);
        }
    }

    /// The repository folder in the hub: `models--org--name`, or `models--local--<name>`.
    #[must_use]
    pub fn repo_folder(&self) -> String {
        match &self.source {
            Source::Huggingface { repo } => format!("models--{}", repo.replace('/', "--")),
            Source::Url | Source::Local => format!("models--local--{}", self.name),
        }
    }

    /// The file at `path`, if the entry has one.
    #[must_use]
    pub fn file(&self, path: &str) -> Option<&ModelFile> {
        self.files.iter().find(|f| f.path == path)
    }

    /// Total bytes of the files.
    #[must_use]
    pub fn total_size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }

    /// Checks every rule of the data model.
    ///
    /// # Errors
    /// [`ModelsError::BadManifest`] naming the first broken rule.
    pub fn validate(&self) -> Result<()> {
        check_name(&self.name)?;
        if !is_hex(&self.revision, 40) {
            return Err(ModelsError::bad(format!(
                "{}: revision must be 40 hex digits",
                self.name
            )));
        }
        if let Some(b) = &self.branch
            && (b.is_empty()
                || !b
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)))
        {
            return Err(ModelsError::bad(format!("{}: bad branch {b:?}", self.name)));
        }
        match &self.source {
            Source::Huggingface { repo } => check_repo(repo)?,
            Source::Url | Source::Local => {
                if self.revision != Self::local_revision(&self.files) {
                    return Err(ModelsError::bad(format!(
                        "{}: revision does not match the file list",
                        self.name
                    )));
                }
            }
        }
        if self.files.is_empty() {
            return Err(ModelsError::bad(format!("{}: no files", self.name)));
        }
        let mut seen = HashSet::new();
        for f in &self.files {
            self.check_file(f)?;
            if !seen.insert(f.path.as_str()) {
                return Err(ModelsError::bad(format!(
                    "{}: {} listed twice",
                    self.name, f.path
                )));
            }
        }
        self.check_kind()
    }

    fn check_file(&self, f: &ModelFile) -> Result<()> {
        let n = &self.name;
        check_path(&f.path).map_err(|r| ModelsError::bad(format!("{n}: {}: {r}", f.path)))?;
        if !is_hex(&f.sha256, 64) {
            return Err(ModelsError::bad(format!(
                "{n}: {}: sha256 must be 64 hex",
                f.path
            )));
        }
        if let Some(e) = &f.etag
            && !(is_hex(e, 40) || is_hex(e, 64))
        {
            return Err(ModelsError::bad(format!(
                "{n}: {}: etag must be 40 or 64 hex",
                f.path
            )));
        }
        match (&self.source, &f.url) {
            (Source::Url, Some(u)) if secure_url(u) => Ok(()),
            (Source::Url, _) => Err(ModelsError::bad(format!(
                "{n}: {}: needs an https url",
                f.path
            ))),
            (_, Some(_)) => Err(ModelsError::bad(format!(
                "{n}: {}: url is only for url sources",
                f.path
            ))),
            (_, None) => Ok(()),
        }
    }

    fn check_kind(&self) -> Result<()> {
        let n = &self.name;
        match (self.kind, &self.derived) {
            (Kind::Derived, None) => {
                return Err(ModelsError::bad(format!("{n}: derived needs [derived]")));
            }
            (Kind::Derived, Some(d)) => {
                if d.from.is_empty() || !d.from.iter().all(|h| is_hex(h, 64)) {
                    return Err(ModelsError::bad(format!(
                        "{n}: derived.from needs SHA-256 values"
                    )));
                }
                if d.converter.name.is_empty() || d.converter.version.is_empty() {
                    return Err(ModelsError::bad(format!(
                        "{n}: converter needs a name and version"
                    )));
                }
            }
            (_, Some(_)) => {
                return Err(ModelsError::bad(format!(
                    "{n}: [derived] on a non-derived entry"
                )));
            }
            (_, None) => {}
        }
        match (self.kind, &self.adapter) {
            (Kind::Adapter, None) => Err(ModelsError::bad(format!("{n}: adapter needs [adapter]"))),
            (Kind::Adapter, Some(a)) => match a.strength {
                Some(s) if !(0.0..=2.0).contains(&s) => {
                    Err(ModelsError::bad(format!("{n}: strength must be 0.0–2.0")))
                }
                _ => Ok(()),
            },
            (_, Some(_)) => Err(ModelsError::bad(format!(
                "{n}: [adapter] on a non-adapter entry"
            ))),
            (_, None) => Ok(()),
        }
    }
}

/// `https`, or `http` to this machine (tests and local mirrors).
fn secure_url(u: &str) -> bool {
    u.starts_with("https://")
        || ["http://127.0.0.1", "http://localhost", "http://[::1]"]
            .iter()
            .any(|p| {
                u.strip_prefix(p)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with([':', '/']))
            })
}

pub(crate) fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(crate) fn check_name(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b));
    if ok {
        Ok(())
    } else {
        Err(ModelsError::bad(format!(
            "name {name:?} must match [a-z0-9][a-z0-9._-]{{0,63}}"
        )))
    }
}

fn check_repo(repo: &str) -> Result<()> {
    let part = |p: &str| {
        !p.is_empty()
            && p != "."
            && p != ".."
            && p.chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
    };
    match repo.split_once('/') {
        Some((org, name)) if part(org) && part(name) => Ok(()),
        _ => Err(ModelsError::bad(format!("repo {repo:?} must be org/name"))),
    }
}

fn check_path(path: &str) -> std::result::Result<(), &'static str> {
    if path.is_empty() || path.starts_with('/') || path.contains('\\') {
        return Err("must be a relative /-separated path");
    }
    for seg in path.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err("has an empty, . or .. segment");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_revision_ignores_order() {
        let a = ModelFile::new("a", 1, "0".repeat(64));
        let b = ModelFile::new("b", 2, "1".repeat(64));
        assert_eq!(
            Manifest::local_revision(&[a.clone(), b.clone()]),
            Manifest::local_revision(&[b, a])
        );
    }

    #[test]
    fn paths() {
        assert!(check_path("a/b.json").is_ok());
        for bad in ["", "/a", "a//b", "a/../b", "./a", "a\\b"] {
            assert!(check_path(bad).is_err(), "{bad}");
        }
    }
}
