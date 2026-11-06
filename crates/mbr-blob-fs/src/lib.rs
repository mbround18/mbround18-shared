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
#![forbid(unsafe_code)]

#[cfg(feature = "digest")]
pub mod digest;
mod path;
mod store;

pub use store::{DEFAULT_DIR_MODE, DEFAULT_FILE_MODE, FsBlobStore, FsBlobStoreBuilder, Sidecar};
