//! Resumable, out-of-order chunked uploads that survive reloads and device changes: the server
//! half of offroad's upload protocol (spec 014, `contracts/resumable-http.md`).
//!
//! A client [`start`](Uploads::start)s a file and gets an id derived from
//! `scope/name`, size, modification time and chunk size ([`mbr_offline::upload_id`]), so the
//! same file on another device or after a reload finds the same upload. Chunks arrive in any
//! order, in parallel, each checked against its CRC-32, and are staged on local disk
//! (`<root>/<id>/<n>.part`). [`status`](Uploads::status) lists what is in.
//! [`complete`](Uploads::complete) joins the chunks and hands the file to a [`Store`],
//! retrying with doubling backoff. [`sweep`](Uploads::sweep) removes abandoned uploads.
//!
//! Stores: `MemStore` (feature `mem`) and `BlobStoreSink<B: BlobStore>` (feature `blob`).
//! Feature `axum` adds `router(uploads)` with `application/problem+json` errors.
//!
//! # Wiring example
//!
//! ```no_run
//! # #[cfg(all(feature = "axum", feature = "mem"))]
//! # fn demo() -> mbr_resumable::Result<()> {
//! use std::time::Duration;
//! use axum::Router;
//! use mbr_resumable::{MemStore, Uploads};
//!
//! let uploads = Uploads::builder("/var/lib/app/uploads", MemStore::new())
//!     .chunk_size(1 << 20)
//!     .build()?;
//! let app: Router = Router::new().nest("/api/uploads", mbr_resumable::router(uploads.clone()));
//! tokio::spawn(uploads.clone().sweep_every(Duration::from_secs(3600)));
//! # Ok(()) }
//! # fn main() {}
//! ```
#![forbid(unsafe_code)]

#[cfg(feature = "blob")]
mod blob;
mod error;
mod manifest;
#[cfg(feature = "mem")]
mod mem;
mod metrics;
#[cfg(feature = "axum")]
mod router;
mod staging;
mod store;
mod sweep;
mod uploads;

#[cfg(feature = "blob")]
pub use blob::BlobStoreSink;
pub use error::{Result, ResumableError, codes};
pub use manifest::Manifest;
pub use mbr_offline::{UploadState, UploadStatus};
#[cfg(feature = "mem")]
pub use mem::MemStore;
pub use metrics::{UPLOAD_BYTES_TOTAL, UploadMetrics};
#[cfg(feature = "axum")]
pub use router::{BODY_SLACK, RouterOptions, X_CRC32, router, router_with};
pub use store::Store;
pub use uploads::{
    DEFAULT_CHUNK_SIZE, DEFAULT_MAX_SIZE, DEFAULT_STORE_ATTEMPTS, DEFAULT_STORE_BACKOFF,
    DEFAULT_SWEEP_AFTER, MAX_CHUNK_SIZE, MAX_COLLISION_SUFFIX, MAX_NAME_BYTES, MAX_SCOPE_BYTES,
    MIN_CHUNK_SIZE, StartRequest, Uploads, UploadsBuilder,
};
