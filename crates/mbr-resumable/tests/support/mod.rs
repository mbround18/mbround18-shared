//! Shared helpers for the `mbr-resumable` integration tests.
#![allow(
    dead_code,
    unreachable_pub,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::cast_possible_truncation
)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use mbr_offline::{UploadState, UploadStatus, crc32};
use mbr_resumable::{MemStore, StartRequest, Uploads};

/// One MiB, the smallest chunk size.
pub const MIB: u64 = 1 << 20;

/// A start request in scope `sema-2026` with `modified = 1`.
pub fn req(name: &str, size: u64) -> StartRequest {
    StartRequest::new("sema-2026", name, size, 1)
}

/// Deterministic file bytes: a byte pattern seeded by `seed`.
pub fn file_bytes(size: u64, seed: u8) -> Vec<u8> {
    // A pattern of prime length, copied with memcpy: debug builds stay fast, and no two
    // 1 MiB-aligned chunks of the same length are equal, so a misplaced chunk shows up.
    const PERIOD: u64 = 4093;
    let pattern: Vec<u8> = (0..PERIOD)
        .map(|i| {
            (i as u8)
                .wrapping_mul(31)
                .wrapping_add(seed)
                .rotate_left((i % 7) as u32)
        })
        .collect();
    let size = size as usize;
    let mut out = Vec::with_capacity(size);
    while out.len() < size {
        let take = pattern.len().min(size - out.len());
        out.extend_from_slice(&pattern[..take]);
    }
    out
}

/// Bytes of chunk `n` of `file` at `chunk_size`.
pub fn chunk(file: &[u8], chunk_size: u64, n: u32) -> &[u8] {
    let start = (u64::from(n) * chunk_size) as usize;
    let end = (start + chunk_size as usize).min(file.len());
    &file[start..end]
}

/// `Uploads` over `root` with 1 MiB chunks and the given store.
pub fn uploads(root: &Path, store: MemStore) -> Uploads<MemStore> {
    Uploads::builder(root, store).build().unwrap()
}

/// Send every chunk of `file` for `status`.
pub async fn put_all(u: &Uploads<MemStore>, status: &UploadStatus, file: &[u8]) {
    for n in 0..status.chunks {
        let bytes = chunk(file, u64::from(status.chunk_size), n);
        u.put_chunk(&status.id, n, bytes, crc32(bytes))
            .await
            .unwrap();
    }
}

/// Poll `status` until it leaves `Storing` (sleeps are virtual under paused time).
pub async fn settle(u: &Uploads<MemStore>, id: &str) -> UploadStatus {
    for _ in 0..10_000 {
        let s = u.status(id).await.unwrap();
        if s.state != UploadState::Storing {
            return s;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("upload {id} is still storing");
}

/// File names in an upload's staging directory, sorted.
pub fn staged(root: &Path, id: &str) -> Vec<String> {
    let dir: PathBuf = root.join(id);
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|d| {
            d.map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}
