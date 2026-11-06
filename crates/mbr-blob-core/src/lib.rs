//! Object-storage port: `BlobKey`, `Body`, the `BlobStore` and `Presign` traits, `BlobError`,
//! `Prefixed<S>` and (feature `mem`) an in-memory store.
//!
//! Part of feature 007 (storage); see `specs/007-storage/contracts/blob-store.md`.
//!
//! # Wiring example
//!
//! ```
//! # #[cfg(feature = "mem")]
//! async fn demo() -> mbr_blob_core::Result<()> {
//!     use std::time::Duration;
//!     use mbr_blob_core::{BlobKey, BlobStore, Body, MemoryBlobStore, Prefixed, Presign, PutOptions, UploadConstraints};
//!
//!     let store = Prefixed::new(MemoryBlobStore::new(), "tenants/acme")?; // swap the inner store for S3/fs
//!     let key = BlobKey::new("docs/readme.md")?;
//!     let meta = store
//!         .put(&key, Body::from("# hi"), PutOptions::default().content_type("text/markdown"))
//!         .await?;
//!     assert_eq!(meta.size, 4);
//!     let constraints = UploadConstraints { max_size: Some(10 << 20), content_type: Some("text/markdown".into()) };
//!     let ticket = store.upload_ticket(&key, Duration::from_secs(300), constraints).await?;
//!     tracing::info!(url = %mbr_blob_core::scrub_url(&ticket.url), "issued upload ticket");
//!     Ok(())
//! }
//! # fn main() {}
//! ```
#![forbid(unsafe_code)]

mod error;
mod key;
#[cfg(feature = "mem")]
mod mem;
mod prefix;
mod store;
mod types;

pub use error::{BlobError, BoxError, Result, scrub_url, scrub_url_str};
pub use key::{BlobKey, MAX_KEY_BYTES};
#[cfg(feature = "mem")]
pub use mem::MemoryBlobStore;
pub use prefix::Prefixed;
pub use store::{
    BlobStore, BlobStoreDyn, DynBlobStore, MAX_PRESIGN_TTL, Presign, UploadConstraints,
    UploadTicket, check_presign_ttl,
};
pub use types::{Blob, BlobMeta, Body, ListPage, PutOptions};
