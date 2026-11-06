//! Storage-agnostic core: `StoreError`, keyset `Cursor`/`Page`/`Limit`, and the `KvStore` and
//! `JobQueue` ports every adapter implements.
//!
//! Part of feature 007 (storage); see `specs/007-storage/spec.md`. The in-memory adapters behind
//! feature `mem` are driven by an [`mbr_testkit::Clock`] so tests never sleep.
#![forbid(unsafe_code)]

mod cursor;
mod error;
pub mod jobs;
pub mod kv;

pub use cursor::{Cursor, Keyset, Limit, Page};
pub use error::{BoxError, Result, StoreError};
pub use jobs::{Backoff, Job, JobId, JobQueue};
pub use kv::{KvEntry, KvStore};
#[cfg(feature = "mem")]
pub use {jobs::MemoryJobQueue, kv::MemoryKv};
