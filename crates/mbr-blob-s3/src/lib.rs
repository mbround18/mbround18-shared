//! S3-compatible `BlobStore` over `object_store`: multipart uploads, presigned GET/PUT, bucket
//! bootstrap and CORS.
//!
//! [`S3Config::from_env`] reads `S3_*`, [`S3BlobStore::connect`] builds the client (path-style
//! and plain HTTP only when configured), bodies above 16 MiB or of unknown size stream through
//! multipart uploads, and every error that might carry a URL is scrubbed of its query string
//! before it is returned.
//!
//! Part of feature 007 (storage); see `specs/007-storage/contracts/blob-store.md`.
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
