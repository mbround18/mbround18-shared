//! File locks: the Hugging Face cache's `.locks` files and our in-use locks (R6).
//!
//! `std::fs::File::lock` is `flock` on Linux, the same lock Python's `filelock` takes, so a
//! `hf download` and this crate never write one blob at once. Closing the file releases the
//! lock, crashes included.

use std::collections::HashMap;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::error::{ModelsError, Result};

/// A held lock; dropping it releases the lock.
#[derive(Debug)]
pub(crate) struct FileLock {
    _file: File,
}

fn open(path: &Path) -> Result<File> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(ModelsError::io(parent))?;
    }
    File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .map_err(ModelsError::io(path))
}

async fn blocking(path: &Path, shared: bool) -> Result<FileLock> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let file = open(&path)?;
        if shared {
            file.lock_shared()
        } else {
            file.lock()
        }
        .map_err(ModelsError::io(&path))?;
        Ok(FileLock { _file: file })
    })
    .await
    .map_err(|e| ModelsError::Io {
        path: PathBuf::new(),
        source: std::io::Error::other(e),
    })?
}

/// Waits for an exclusive lock on `path`.
#[cfg_attr(not(feature = "download"), allow(dead_code))]
pub(crate) async fn exclusive(path: &Path) -> Result<FileLock> {
    blocking(path, false).await
}

/// Waits for a shared lock on `path`.
pub(crate) async fn shared(path: &Path) -> Result<FileLock> {
    blocking(path, true).await
}

/// An exclusive lock on `path` if nobody holds one, else `None`.
pub(crate) fn try_exclusive(path: &Path) -> Result<Option<FileLock>> {
    let file = open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(FileLock { _file: file })),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(ModelsError::Io {
            path: path.to_path_buf(),
            source: e,
        }),
    }
}

/// One async mutex per key, so tasks in one process queue here instead of each tying up a
/// blocking thread on the same file lock.
#[derive(Debug, Default, Clone)]
#[cfg_attr(not(feature = "download"), allow(dead_code))]
pub(crate) struct Keyed {
    map: Arc<Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>>,
}

#[cfg_attr(not(feature = "download"), allow(dead_code))]
impl Keyed {
    pub(crate) fn get(&self, key: &Path) -> Arc<tokio::sync::Mutex<()>> {
        let mut map = self
            .map
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Arc::clone(map.entry(key.to_path_buf()).or_default())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    #[tokio::test]
    async fn shared_blocks_exclusive_try() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("l/x.lock");
        let a = shared(&p).await.unwrap();
        let b = shared(&p).await.unwrap();
        assert!(try_exclusive(&p).unwrap().is_none());
        drop((a, b));
        assert!(try_exclusive(&p).unwrap().is_some());
    }
}
