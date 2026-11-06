//! Object-storage port: `BlobKey`, `Body`, the `BlobStore` and `Presign` traits, `BlobError`,
//! `Prefixed<S>` and (feature `mem`) an in-memory store.
//!
//! Part of feature 007 (storage); see `specs/007-storage/contracts/blob-store.md`.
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
