//! Content digests of files on disk and content-addressed keys (feature `digest`).

use std::io;
use std::path::Path;

use mbr_blob_core::{BlobKey, Result};
use tokio::io::AsyncReadExt as _;

const CHUNK: usize = 64 * 1024;

/// SHA-256 of the file at `path`, streamed.
///
/// # Errors
/// Any I/O error opening or reading the file.
pub async fn sha256_file(path: impl AsRef<Path>) -> io::Result<[u8; 32]> {
    use sha2::Digest as _;
    let mut hasher = sha2::Sha256::new();
    read_chunks(path.as_ref(), |chunk| hasher.update(chunk)).await?;
    Ok(hasher.finalize().into())
}

/// BLAKE3 of the file at `path`, streamed.
///
/// # Errors
/// Any I/O error opening or reading the file.
pub async fn blake3_file(path: impl AsRef<Path>) -> io::Result<[u8; 32]> {
    let mut hasher = blake3::Hasher::new();
    read_chunks(path.as_ref(), |chunk| {
        hasher.update(chunk);
    })
    .await?;
    Ok(*hasher.finalize().as_bytes())
}

/// `prefix/ab/cd/abcd…`: a fan-out key from a digest (`prefix` may be empty, must otherwise be a
/// valid prefix ending in `/`).
///
/// # Errors
/// `InvalidKey` when `prefix` is malformed or the result is too long.
pub fn content_key(prefix: &str, digest: &[u8]) -> Result<BlobKey> {
    BlobKey::validate_prefix(prefix)?;
    let hex = hex::encode(digest);
    let (a, b) = (hex.get(0..2).unwrap_or("00"), hex.get(2..4).unwrap_or("00"));
    BlobKey::new(format!("{prefix}{a}/{b}/{hex}"))
}

async fn read_chunks(path: &Path, mut f: impl FnMut(&[u8])) -> io::Result<()> {
    let mut file = tokio::fs::File::open(path).await?;
    let mut buf = vec![0u8; CHUNK];
    loop {
        let n = file.read(&mut buf).await?;
        if n == 0 {
            return Ok(());
        }
        f(&buf[..n]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn known_digests() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("abc");
        tokio::fs::write(&path, b"abc").await.unwrap();
        assert_eq!(
            hex::encode(sha256_file(&path).await.unwrap()),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hex::encode(blake3_file(&path).await.unwrap()),
            "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85"
        );
    }

    #[test]
    fn content_keys() {
        let k = content_key("objects/", &[0xab, 0xcd, 0xef]).unwrap();
        assert_eq!(k.as_str(), "objects/ab/cd/abcdef");
        assert_eq!(
            content_key("", &[0x01, 0x02]).unwrap().as_str(),
            "01/02/0102"
        );
        assert!(content_key("/bad", &[1]).is_err());
    }
}
