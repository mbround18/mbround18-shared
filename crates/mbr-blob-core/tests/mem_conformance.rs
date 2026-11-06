//! T016: `MemoryBlobStore` passes the `BlobStore` and `Presign` contracts.
#![cfg(feature = "mem")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_blob_core::MemoryBlobStore;

mbr_store_testkit::blob_store_conformance!(|| async { MemoryBlobStore::new() });
mbr_store_testkit::presign_conformance!(|| async { MemoryBlobStore::new() });
