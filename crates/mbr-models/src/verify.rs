//! Hashing files, and the stamps that let a verified file skip hashing next time (R8).

use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use crate::error::{ModelsError, Result};

const CHUNK: usize = 8 << 20;

/// Hashes `path` on the blocking pool: `(sha256 hex, bytes)`. Checks `cancel` between
/// 8 MiB chunks.
pub(crate) async fn sha256_file(path: &Path, cancel: &CancellationToken) -> Result<(String, u64)> {
    let path = path.to_path_buf();
    let cancel = cancel.clone();
    let (hasher, len) =
        tokio::task::spawn_blocking(move || hash_into(&path, Sha256::new(), &cancel))
            .await
            .map_err(|e| ModelsError::Io {
                path: PathBuf::new(),
                source: std::io::Error::other(e),
            })??;
    Ok((hex::encode(hasher.finalize()), len))
}

/// Feeds the whole of `path` into `hasher` (blocking).
pub(crate) fn hash_into(
    path: &Path,
    mut hasher: Sha256,
    cancel: &CancellationToken,
) -> Result<(Sha256, u64)> {
    let mut f = std::fs::File::open(path).map_err(ModelsError::io(path))?;
    let mut buf = vec![0u8; CHUNK];
    let mut len = 0u64;
    loop {
        if cancel.is_cancelled() {
            return Err(ModelsError::Cancelled);
        }
        let n = f.read(&mut buf).map_err(ModelsError::io(path))?;
        if n == 0 {
            return Ok((hasher, len));
        }
        hasher.update(&buf[..n]);
        len += n as u64;
    }
}

/// A file's identity: device, inode, size and modification time in nanoseconds.
fn identity(path: &Path) -> Option<String> {
    let md = std::fs::metadata(path).ok()?;
    let mtime = md
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(format!("{} {} {} {mtime}", md.dev(), md.ino(), md.len()))
    }
    #[cfg(not(unix))]
    {
        Some(format!("{} {mtime}", md.len()))
    }
}

/// The stamp file for a content hash.
pub(crate) fn stamp_path(records: &Path, sha256: &str) -> PathBuf {
    records.join("verified").join(sha256)
}

/// Whether `path` is the very file that was hashed to `sha256` and stamped.
pub(crate) fn stamp_matches(records: &Path, sha256: &str, path: &Path) -> bool {
    let Ok(saved) = std::fs::read_to_string(stamp_path(records, sha256)) else {
        return false;
    };
    identity(path).is_some_and(|id| id == saved)
}

/// Records that `path` hashed to `sha256`. Failing to write a stamp only costs a re-hash.
pub(crate) fn write_stamp(records: &Path, sha256: &str, path: &Path) {
    let Some(id) = identity(path) else { return };
    let stamp = stamp_path(records, sha256);
    if let Some(parent) = stamp.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = stamp.with_extension("tmp");
    if std::fs::write(&tmp, id).is_ok() {
        let _ = std::fs::rename(&tmp, &stamp);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    #[tokio::test]
    async fn hashes_and_stamps() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("f");
        std::fs::write(&file, b"hello").unwrap();
        let (sha, len) = sha256_file(&file, &CancellationToken::new()).await.unwrap();
        assert_eq!(len, 5);
        assert_eq!(
            sha,
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
        let records = dir.path().join("records");
        assert!(!stamp_matches(&records, &sha, &file));
        write_stamp(&records, &sha, &file);
        assert!(stamp_matches(&records, &sha, &file));
        let other = dir.path().join("g");
        std::fs::write(&other, b"hello").unwrap();
        assert!(
            !stamp_matches(&records, &sha, &other),
            "a copy is not the stamped file"
        );
        std::fs::write(&file, b"hellO").unwrap();
        let _ = std::fs::File::options()
            .append(true)
            .open(&file)
            .unwrap()
            .set_modified(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(5));
        assert!(!stamp_matches(&records, &sha, &file));
    }

    #[tokio::test]
    async fn cancel_stops_hashing() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("f");
        std::fs::write(&file, b"x").unwrap();
        let cancel = CancellationToken::new();
        cancel.cancel();
        let err = sha256_file(&file, &cancel).await.unwrap_err();
        assert_eq!(err.code(), "cancelled");
    }
}
