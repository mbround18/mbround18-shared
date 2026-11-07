//! [`Manifest`]: the on-disk record of one upload.

use mbr_offline::{UploadState, UploadStatus};
use serde::{Deserialize, Serialize};

/// What `<staging>/<id>/manifest.json` holds. Written to `manifest.json.tmp`, then renamed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// [`mbr_offline::upload_id`] of `key`, size, modification time and chunk size.
    pub id: String,
    /// `scope/name` as the client sent it.
    pub key: String,
    /// The key the file is stored under (`name-2.ext` on a collision).
    pub stored_key: String,
    /// File size in bytes.
    pub size: u64,
    /// Bytes per chunk (the server's chunk size when the upload began).
    pub chunk_size: u32,
    /// Number of chunks.
    pub chunks: u32,
    /// Where the upload is.
    pub state: UploadState,
    /// Why the store refused it, when `state` is `failed`.
    pub error: Option<String>,
    /// The store already had the file at this size; nothing was staged.
    pub skipped: bool,
    /// When `start` created it (ms since the Unix epoch, from the configured clock). `sweep`
    /// measures age from here.
    pub created_ms: i64,
}

impl Manifest {
    /// Expected length of chunk `n`, `None` past the end.
    #[must_use]
    pub fn chunk_len(&self, n: u32) -> Option<u64> {
        if n >= self.chunks {
            return None;
        }
        let start = u64::from(n) * u64::from(self.chunk_size);
        Some((start + u64::from(self.chunk_size)).min(self.size) - start)
    }

    /// The wire status with `received` (sorted by the caller).
    #[must_use]
    pub fn status(&self, received: Vec<u32>) -> UploadStatus {
        UploadStatus {
            id: self.id.clone(),
            key: self.key.clone(),
            stored_key: self.stored_key.clone(),
            size: self.size,
            chunk_size: self.chunk_size,
            chunks: self.chunks,
            state: self.state,
            error: self.error.clone(),
            skipped: self.skipped,
            received,
        }
    }

    /// The scope part of `key` (everything before the last `/`).
    #[must_use]
    pub fn scope(&self) -> &str {
        self.key.rsplit_once('/').map_or("", |(scope, _)| scope)
    }
}
