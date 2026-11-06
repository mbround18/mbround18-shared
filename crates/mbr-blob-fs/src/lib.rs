//! Filesystem `BlobStore`: atomic temp+fsync+rename writes, restrictive modes, metadata sidecars
//! and write-once mode.
//!
//! Objects live at `<root>/<key>`; `content_type` / `cache_control` (and, with feature `digest`,
//! a BLAKE3 etag) live in a `<path>.mbrmeta` sidecar. Every write goes to a hidden temp file in
//! the target directory, is fsynced, renamed over the destination, and the directory is fsynced,
//! so readers see either the old or the new object. Keys that resolve through a symlink leaving
//! the root are rejected before any I/O.
//!
//! Part of feature 007 (storage); see `specs/007-storage/contracts/blob-store.md`.
//!
//! # Wiring example
//!
//! ```
//! use mbr_blob_core::{BlobKey, BlobStore, Body, PutOptions};
//! use mbr_blob_fs::FsBlobStore;
//!
//! async fn demo() -> mbr_blob_core::Result<()> {
//!     let store = FsBlobStore::builder("/var/lib/app/blobs")
//!         .write_once(true)          // immutable artefacts: a second put is AlreadyExists
//!         .open()                    // mkdir -p 0700, canonicalise, must be a directory
//!         .await?;
//!     let key = BlobKey::new("reports/2026/q1.pdf")?;
//!     let meta = store
//!         .put(&key, Body::from(vec![0u8; 16]), PutOptions::default().content_type("application/pdf"))
//!         .await?;
//!     assert_eq!(meta.content_type.as_deref(), Some("application/pdf")); // from the sidecar on head/get
//!     // register `store.clone()` as the hard health check "blob": Down when the root is gone or read-only
//!     Ok(())
//! }
//! # fn main() {}
//! ```
#![forbid(unsafe_code)]

#[cfg(feature = "digest")]
pub mod digest;
mod path;
mod store;

pub use store::{DEFAULT_DIR_MODE, DEFAULT_FILE_MODE, FsBlobStore, FsBlobStoreBuilder, Sidecar};
