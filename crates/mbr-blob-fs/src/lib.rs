//! Filesystem `BlobStore`: atomic temp+fsync+rename writes, restrictive modes, metadata sidecars and write-once mode.
//!
//! Part of feature 007 (storage); see `specs/007-storage/spec.md`.
#![forbid(unsafe_code)]
