use serde::{Deserialize, Serialize};

use crate::OfflineError;

/// How a file splits into chunks: `chunks = ⌈size / chunk_size⌉`, the last one may be short.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChunkPlan {
    /// File size in bytes.
    pub size: u64,
    /// Bytes per chunk.
    pub chunk_size: u32,
    /// Number of chunks.
    pub chunks: u32,
}

impl ChunkPlan {
    /// Plan `size` bytes in `chunk_size` pieces.
    ///
    /// # Errors
    /// [`OfflineError::EmptyFile`] for `size == 0`; [`OfflineError::InvalidConfig`] for a zero
    /// chunk size or more than `u32::MAX` chunks.
    pub fn new(size: u64, chunk_size: u32) -> Result<Self, OfflineError> {
        if size == 0 {
            return Err(OfflineError::EmptyFile);
        }
        if chunk_size == 0 {
            return Err(OfflineError::InvalidConfig(
                "chunk size must be positive".into(),
            ));
        }
        let chunks = u32::try_from(size.div_ceil(u64::from(chunk_size)))
            .map_err(|_| OfflineError::InvalidConfig("too many chunks".into()))?;
        Ok(Self {
            size,
            chunk_size,
            chunks,
        })
    }

    /// Byte range `[start, end)` of chunk `n`, or `None` past the end.
    #[must_use]
    pub fn range(&self, n: u32) -> Option<(u64, u64)> {
        if n >= self.chunks {
            return None;
        }
        let start = u64::from(n) * u64::from(self.chunk_size);
        Some((start, (start + u64::from(self.chunk_size)).min(self.size)))
    }

    /// Length of chunk `n`.
    #[must_use]
    pub fn len(&self, n: u32) -> Option<u64> {
        self.range(n).map(|(s, e)| e - s)
    }
}
