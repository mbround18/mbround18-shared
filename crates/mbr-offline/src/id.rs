use sha2::{Digest, Sha256};

/// The resumable upload id: SHA-256 over
/// `key \0 size_le64 \0 modified_i64_le \0 chunk_size_le32 \0`, hex of the first 12 bytes.
///
/// The same file (`scope/name`, size, modification time) at the same chunk size gets the same
/// id on every device, so a second device resumes the first one's upload.
#[must_use]
pub fn upload_id(key: &str, size: u64, modified_ms: i64, chunk_size: u32) -> String {
    let mut h = Sha256::new();
    h.update(key.as_bytes());
    h.update([0]);
    h.update(size.to_le_bytes());
    h.update([0]);
    h.update(modified_ms.to_le_bytes());
    h.update([0]);
    h.update(chunk_size.to_le_bytes());
    h.update([0]);
    hex::encode(&h.finalize()[..12])
}
