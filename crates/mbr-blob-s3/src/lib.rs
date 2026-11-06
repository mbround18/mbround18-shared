//! S3-compatible `BlobStore` over `object_store`: multipart uploads, presigned GET/PUT, bucket
//! bootstrap and CORS.
//!
//! [`S3Config::from_env`] reads `S3_*`, [`S3BlobStore::connect`] builds the client (path-style
//! and plain HTTP only when configured), bodies above 16 MiB or of unknown size stream through
//! multipart uploads, and every error that might carry a URL is scrubbed of its query string
//! before it is returned.
//!
//! Part of feature 007 (storage); see `specs/007-storage/contracts/blob-store.md`.
//!
//! # Wiring example
//!
//! ```
//! use std::time::Duration;
//! use mbr_blob_core::{BlobKey, BlobStore, Body, Presign, PutOptions, UploadConstraints};
//! use mbr_blob_s3::{S3BlobStore, S3Config};
//!
//! fn start() -> mbr_blob_core::Result<S3BlobStore> {
//!     let store = S3BlobStore::connect(S3Config::from_env()?)?; // offline; S3_* variables
//!     // register `store.clone()` as the hard health check "s3"
//!     Ok(store)
//! }
//!
//! # #[cfg(feature = "bucket-admin")]
//! async fn provision(store: &S3BlobStore) -> mbr_blob_core::Result<()> {
//!     store.ensure_bucket(true).await?;                      // `false` only checks
//!     store.apply_cors(&store.default_cors()).await          // from S3_CORS_ORIGINS
//! }
//!
//! async fn upload_flow(store: &S3BlobStore) -> mbr_blob_core::Result<()> {
//!     let key = BlobKey::new("uploads/u1/avatar.png")?;
//!     let constraints = UploadConstraints { max_size: Some(5 << 20), content_type: Some("image/png".into()) };
//!     let ticket = store.upload_ticket(&key, Duration::from_secs(600), constraints).await?; // browser PUTs ticket.url
//!     tracing::info!(url = %mbr_blob_core::scrub_url(&ticket.url), "ticket issued");
//!     store.put(&key, Body::from("server-side write"), PutOptions::default().create_only()).await?; // AlreadyExists if the client won
//!     Ok(())
//! }
//! # fn main() {}
//! ```
#![forbid(unsafe_code)]

mod admin;
mod config;
mod error;
mod multipart;
mod presign;
mod store;

pub use admin::CorsRule;
pub use config::{BucketPrefix, S3Config};
pub use error::{classify, scrub_text};
pub use multipart::{MULTIPART_IN_FLIGHT, MULTIPART_PART_SIZE, MULTIPART_THRESHOLD};
pub use object_store;
pub use store::S3BlobStore;
