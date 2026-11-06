//! Key → path mapping and the canonical-root escape check.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use mbr_blob_core::{BlobError, BlobKey, Result};

/// Suffix of the metadata sidecar next to each object.
pub(crate) const SIDECAR_SUFFIX: &str = ".mbrmeta";
/// Suffix of in-flight temp files (`.<name>.<unique>.tmp`).
pub(crate) const TMP_SUFFIX: &str = ".tmp";

/// Keys that would collide with the adapter's own files.
pub(crate) fn reject_reserved(key: &BlobKey) -> Result<()> {
    let name = key.file_name();
    if name.ends_with(SIDECAR_SUFFIX) {
        return Err(BlobError::invalid_key(format!(
            "'{SIDECAR_SUFFIX}' suffix is reserved for sidecars"
        )));
    }
    if is_temp_name(name) {
        return Err(BlobError::invalid_key(
            "'.<name>.tmp' is reserved for in-flight writes",
        ));
    }
    Ok(())
}

/// `.something.tmp`: the adapter's temp-file shape.
pub(crate) fn is_temp_name(name: &str) -> bool {
    name.starts_with('.') && name.ends_with(TMP_SUFFIX)
}

/// `<root>/<segment>/<segment>…` without touching the filesystem.
pub(crate) fn data_path(root: &Path, key: &BlobKey) -> PathBuf {
    let mut path = root.to_path_buf();
    for segment in key.segments() {
        path.push(segment);
    }
    path
}

/// `<path>.mbrmeta`.
pub(crate) fn sidecar_path(path: &Path) -> PathBuf {
    let mut s: OsString = path.as_os_str().to_owned();
    s.push(SIDECAR_SUFFIX);
    PathBuf::from(s)
}

/// Resolve the deepest existing ancestor of `path` (or `path` itself) and require it to stay
/// under the already-canonical `root`. Catches symlinked directories or files pointing outside.
pub(crate) async fn check_within_root(root: &Path, path: &Path) -> Result<()> {
    let mut probe: Option<&Path> = Some(path);
    while let Some(candidate) = probe {
        match tokio::fs::canonicalize(candidate).await {
            Ok(real) => {
                return if real.starts_with(root) {
                    Ok(())
                } else {
                    Err(BlobError::invalid_key(
                        "key resolves outside the store root",
                    ))
                };
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                probe = candidate.parent();
            }
            Err(e) => return Err(BlobError::other(e)),
        }
    }
    Err(BlobError::invalid_key(
        "key resolves outside the store root",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserved_names() {
        assert!(reject_reserved(&BlobKey::new("a/b.mbrmeta").unwrap()).is_err());
        assert!(reject_reserved(&BlobKey::new("a/.b.tmp").unwrap()).is_err());
        assert!(reject_reserved(&BlobKey::new("a/b.tmp").unwrap()).is_ok());
        assert!(reject_reserved(&BlobKey::new("a/.hidden").unwrap()).is_ok());
    }

    #[test]
    fn paths() {
        let key = BlobKey::new("x/y/z.bin").unwrap();
        let p = data_path(Path::new("/root"), &key);
        assert_eq!(p, Path::new("/root/x/y/z.bin"));
        assert_eq!(sidecar_path(&p), Path::new("/root/x/y/z.bin.mbrmeta"));
    }
}
