use serde::{Deserialize, Serialize};

/// Server-side state of one resumable upload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum UploadState {
    /// Accepting chunks.
    Receiving,
    /// All chunks are in; joining and handing the file to the store.
    Storing,
    /// Stored (or skipped because the store already had it).
    Done,
    /// The store refused it after every attempt; chunks are kept, `complete` retries.
    Failed,
}

/// The upload status the resumable endpoints return (contracts/resumable-http.md).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UploadStatus {
    /// [`crate::upload_id`] of the file: 24 hex characters.
    pub id: String,
    /// `scope/name` as the client sent it.
    pub key: String,
    /// The key the file is stored under (`name-2.ext` on a collision).
    pub stored_key: String,
    /// File size in bytes.
    pub size: u64,
    /// Bytes per chunk.
    pub chunk_size: u32,
    /// Number of chunks.
    pub chunks: u32,
    /// Where the upload is.
    pub state: UploadState,
    /// Why the store refused it, when `state` is `failed`.
    pub error: Option<String>,
    /// The store already had this file at this size; nothing was sent.
    pub skipped: bool,
    /// Chunk numbers received, ascending.
    pub received: Vec<u32>,
}
