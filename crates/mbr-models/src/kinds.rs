//! Making manifests for files on disk: derived files, adapters and local assets (R9).

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use tokio_util::sync::CancellationToken;

use crate::error::{ModelsError, Result};
use crate::manifest::{Adapter, Converter, Derived, Kind, Manifest, ModelFile, Source};
use crate::verify::sha256_file;

/// The largest safetensors header read: 100 MB.
pub const MAX_SAFETENSORS_HEADER: u64 = 100_000_000;

impl Manifest {
    /// A local manifest for every file under `dir` (links followed), hashed now. Paths are
    /// relative to `dir`.
    ///
    /// # Errors
    /// `bad_manifest` for a bad name or an empty folder; `io`.
    pub async fn from_dir(name: &str, kind: Kind, dir: impl AsRef<Path>) -> Result<Self> {
        let dir = dir.as_ref();
        let cancel = CancellationToken::new();
        let mut files = Vec::new();
        for (rel, path) in walk(dir)? {
            let (sha256, size) = sha256_file(&path, &cancel).await?;
            files.push(ModelFile::new(rel, size, sha256));
        }
        let mut m = Self {
            name: name.to_owned(),
            kind,
            source: Source::Local,
            files,
            ..Self::default()
        };
        m.fill_revision();
        if kind == Kind::Derived {
            // Placeholder until the caller sets the sources; validated by `derived_from_dir`.
            return Ok(m);
        }
        m.validate()?;
        Ok(m)
    }

    /// A derived entry for the files under `dir`, made by `converter` from `sources` (files of
    /// other entries).
    ///
    /// # Errors
    /// As [`from_dir`](Self::from_dir); `bad_manifest` with no sources.
    pub async fn derived_from_dir(
        name: &str,
        converter: Converter,
        sources: &[&ModelFile],
        dir: impl AsRef<Path>,
    ) -> Result<Self> {
        let mut m = Self::from_dir(name, Kind::Derived, dir).await?;
        m.derived = Some(Derived {
            from: sources.iter().map(|f| f.sha256.clone()).collect(),
            converter,
        });
        m.validate()?;
        Ok(m)
    }

    /// An adapter entry for one safetensors file, its details read from the file's
    /// `__metadata__` where present (base model, trigger words, licence).
    ///
    /// # Errors
    /// `bad_manifest` for a bad name or header; `io`.
    pub async fn adapter_from_safetensors(name: &str, path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let meta = safetensors_metadata(path)?;
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .ok_or_else(|| ModelsError::bad("adapter path has no file name"))?;
        let (sha256, size) = sha256_file(path, &CancellationToken::new()).await?;
        let mut m = Self {
            name: name.to_owned(),
            kind: Kind::Adapter,
            source: Source::Local,
            license: meta.get("modelspec.license").cloned(),
            adapter: Some(Adapter::from_metadata(&meta)),
            files: vec![ModelFile::new(file_name, size, sha256)],
            ..Self::default()
        };
        m.fill_revision();
        m.validate()?;
        Ok(m)
    }
}

impl Adapter {
    /// Details from a safetensors `__metadata__` map (kohya `ss_*` and `modelspec.*` keys):
    /// the base model, and up to five trigger words by frequency.
    #[must_use]
    pub fn from_metadata(meta: &HashMap<String, String>) -> Self {
        let base = meta
            .get("ss_base_model_version")
            .or_else(|| meta.get("modelspec.architecture"))
            .cloned();
        let mut tags: Vec<(String, u64)> = meta
            .get("ss_tag_frequency")
            .and_then(|t| serde_json::from_str::<HashMap<String, HashMap<String, u64>>>(t).ok())
            .map_or_default(|sets| sets.into_values().flatten().collect());
        tags.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        tags.dedup_by(|a, b| a.0 == b.0);
        Self {
            base,
            base_revision: None,
            strength: None,
            triggers: tags
                .into_iter()
                .take(5)
                .map(|(t, _)| t.trim().to_owned())
                .collect(),
        }
    }
}

/// The `__metadata__` of a safetensors file: an 8-byte little-endian header length, then a
/// JSON header. Returns an empty map when there is none.
///
/// # Errors
/// `bad_manifest` for a header over [`MAX_SAFETENSORS_HEADER`] or that isn't JSON; `io`.
pub fn safetensors_metadata(path: &Path) -> Result<HashMap<String, String>> {
    let mut f = std::fs::File::open(path).map_err(ModelsError::io(path))?;
    let mut len = [0u8; 8];
    f.read_exact(&mut len).map_err(ModelsError::io(path))?;
    let len = u64::from_le_bytes(len);
    if len > MAX_SAFETENSORS_HEADER {
        return Err(ModelsError::bad(format!(
            "{}: safetensors header of {len} bytes is too large",
            path.display()
        )));
    }
    let mut header = Vec::new();
    f.take(len)
        .read_to_end(&mut header)
        .map_err(ModelsError::io(path))?;
    let json: serde_json::Value = serde_json::from_slice(&header)
        .map_err(|e| ModelsError::bad(format!("{}: safetensors header: {e}", path.display())))?;
    Ok(json
        .get("__metadata__")
        .and_then(serde_json::Value::as_object)
        .map_or_default(|m| {
            m.iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_owned())))
                .collect()
        }))
}

/// Every regular file under `dir` (links followed), as `(relative /-path, path)`, sorted.
fn walk(dir: &Path) -> Result<Vec<(String, PathBuf)>> {
    let mut out = Vec::new();
    let mut stack = vec![(String::new(), dir.to_path_buf())];
    while let Some((prefix, d)) = stack.pop() {
        for e in std::fs::read_dir(&d).map_err(ModelsError::io(&d))? {
            let e = e.map_err(ModelsError::io(&d))?;
            let p = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            let rel = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            let md = std::fs::metadata(&p).map_err(ModelsError::io(&p))?;
            if md.is_dir() {
                stack.push((rel, p));
            } else if md.is_file() {
                out.push((rel, p));
            }
        }
    }
    out.sort();
    Ok(out)
}
