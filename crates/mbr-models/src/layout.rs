//! Where things live: the Hugging Face hub folder, our records beside it, and the paths
//! inside a repository folder (research R1, R2).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Environment lookups, so tests can resolve paths without touching the process
/// environment. [`ProcessEnv`] reads the real one; a `HashMap<String, String>` works too.
pub trait Env: Send + Sync {
    /// The variable's value, if set and not empty.
    fn var(&self, key: &str) -> Option<String>;
}

/// The process environment.
#[derive(Debug, Clone, Copy, Default)]
pub struct ProcessEnv;

impl Env for ProcessEnv {
    fn var(&self, key: &str) -> Option<String> {
        std::env::var(key).ok().filter(|v| !v.is_empty())
    }
}

impl<S: std::hash::BuildHasher + Send + Sync> Env for HashMap<String, String, S> {
    fn var(&self, key: &str) -> Option<String> {
        self.get(key).filter(|v| !v.is_empty()).cloned()
    }
}

/// The folders the store uses, resolved from the environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folders {
    /// `HF_HOME`: `$XDG_CACHE_HOME/huggingface` or `~/.cache/huggingface` by default.
    pub hf_home: PathBuf,
    /// The hub cache: `HF_HUB_CACHE`, else `HUGGINGFACE_HUB_CACHE`, else `$HF_HOME/hub`.
    pub hub: PathBuf,
    /// Our records: `$HF_HOME/mbr`.
    pub records: PathBuf,
}

impl Folders {
    /// Resolves the folders the way the Hugging Face library does.
    #[must_use]
    pub fn resolve(env: &dyn Env) -> Self {
        let home = env
            .var("HOME")
            .or_else(|| env.var("USERPROFILE"))
            .map_or_else(|| PathBuf::from("."), PathBuf::from);
        let hf_home = env.var("HF_HOME").map_or_else(
            || {
                env.var("XDG_CACHE_HOME")
                    .map_or_else(|| home.join(".cache"), PathBuf::from)
                    .join("huggingface")
            },
            PathBuf::from,
        );
        let hub = env
            .var("HF_HUB_CACHE")
            .or_else(|| env.var("HUGGINGFACE_HUB_CACHE"))
            .map_or_else(|| hf_home.join("hub"), PathBuf::from);
        let records = hf_home.join("mbr");
        Self {
            hf_home,
            hub,
            records,
        }
    }
}

/// `HF_HUB_OFFLINE` and friends: `1`, `ON`, `YES` or `TRUE`, any case.
pub(crate) fn truthy(v: Option<String>) -> bool {
    v.is_some_and(|v| matches!(v.to_ascii_uppercase().as_str(), "1" | "ON" | "YES" | "TRUE"))
}

/// The relative link from `snapshots/<rev>/<path>` to `blobs/<blob>`.
#[must_use]
pub fn relative_blob_link(path: &str, blob: &str) -> PathBuf {
    let depth = path.split('/').count() + 1;
    let mut p = PathBuf::new();
    for _ in 0..depth {
        p.push("..");
    }
    p.join("blobs").join(blob)
}

/// Makes `link` point at `target` (a symlink where the platform allows it, else a copy of
/// `resolved`, the target's real path). Replaces whatever was at `link`.
pub(crate) fn link_or_copy(target: &Path, resolved: &Path, link: &Path) -> std::io::Result<()> {
    if let Some(parent) = link.parent() {
        std::fs::create_dir_all(parent)?;
    }
    match std::fs::symlink_metadata(link) {
        Ok(_) => std::fs::remove_file(link)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    #[cfg(unix)]
    {
        let _ = resolved;
        std::os::unix::fs::symlink(target, link)
    }
    #[cfg(not(unix))]
    {
        let _ = target;
        std::fs::copy(resolved, link).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_climb_one_more_per_folder() {
        assert_eq!(
            relative_blob_link("a.json", "x"),
            PathBuf::from("../../blobs/x")
        );
        assert_eq!(
            relative_blob_link("vae/a.json", "x"),
            PathBuf::from("../../../blobs/x")
        );
    }

    #[test]
    fn truthy_values() {
        for v in ["1", "on", "Yes", "TRUE"] {
            assert!(truthy(Some(v.into())));
        }
        for v in ["0", "no", ""] {
            assert!(!truthy(Some(v.into())));
        }
        assert!(!truthy(None));
    }
}
