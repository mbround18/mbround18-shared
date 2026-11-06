//! Storage-agnostic core: `StoreError`, keyset `Cursor`/`Page`/`Limit`, and the `KvStore` and
//! `JobQueue` ports every adapter implements.
//!
//! Part of feature 007 (storage); see `specs/007-storage/spec.md`. The in-memory adapters behind
//! feature `mem` are driven by an [`mbr_testkit::Clock`] so tests never sleep.
//!
//! # Wiring example
//!
//! ```
//! # #[cfg(feature = "mem")]
//! async fn demo() -> mbr_store_core::Result<()> {
//!     use std::time::Duration;
//!     use mbr_store_core::{Backoff, JobQueue, KvStore, Limit, MemoryJobQueue, MemoryKv};
//!     use mbr_testkit::SystemClock;
//!
//!     let kv = MemoryKv::<serde_json::Value, _>::new(SystemClock);
//!     kv.put("tenant/42", serde_json::json!({ "plan": "pro" }), Some(Duration::from_secs(3600))).await?;
//!     let page = kv.list_prefix("tenant/", Limit { value: 100 }, None).await?; // page.next_cursor continues
//!     assert_eq!(page.items.len(), 1);
//!
//!     let jobs = MemoryJobQueue::<serde_json::Value, _>::new(SystemClock);
//!     jobs.enqueue("email", serde_json::json!({ "to": "a@example.com" }), None).await?;
//!     if let Some(job) = jobs.claim(&["email"], Duration::from_secs(30)).await? {
//!         match send(&job.payload).await {
//!             Ok(()) => jobs.complete(job.id).await?,
//!             Err(e) => jobs.fail(job.id, Backoff::default(), &e.to_string()).await?,
//!         }
//!     }
//!     Ok(())
//! }
//! # async fn send(_: &serde_json::Value) -> Result<(), std::io::Error> { Ok(()) }
//! # fn main() {}
//! ```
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
