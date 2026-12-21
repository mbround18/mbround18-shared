//! Change-feed core: follow an append-only table and deliver each new row once per process,
//! including rows whose transactions commit out of id order.
//!
//! A wake (a database notification) only shortens the wait; a regular poll does the delivering,
//! so a missed wake costs latency, never a row. The [`Relay`] delivers rows as soon as they are
//! seen and advances its cursor only through rows older than a commit grace. Each read runs in
//! its own task under a timeout, so a hung, failing or panicking source is counted in
//! [`FeedMetrics`] and the feed carries on. `mbr-feed-postgres` is the Postgres adapter.
//!
//! Part of spec 035; see `specs/035-pg-change-feed/spec.md` and `docs/guides/feed.md`.
//!
//! # Wiring example
//!
//! Route rows by topic from the in-memory source (feature `mem`):
//!
#![cfg_attr(feature = "mem", doc = "```")]
#![cfg_attr(not(feature = "mem"), doc = "```ignore")]
//! use std::sync::Arc;
//! use std::time::Duration;
//!
//! use mbr_feed_core::{Feed, MemRow, MemSource, RouterSink, Start, TopicRouter};
//!
//! # #[tokio::main(flavor = "current_thread")]
//! # async fn main() {
//! let source = MemSource::<MemRow>::new();
//! let router = Arc::new(TopicRouter::<u64, MemRow>::new(256));
//! let mut world_7 = router.subscribe(7);
//!
//! let sink = RouterSink::new(Arc::clone(&router), |row: &MemRow| row.topic);
//! let feed = Feed::builder("world_events", source.clone(), sink)
//!     .start(Start::After(0))
//!     .spawn()
//!     .expect("valid settings");
//!
//! source.push(MemRow { id: 1, at: source.now(), topic: 7 });
//! feed.wake();
//! let row = tokio::time::timeout(Duration::from_secs(1), world_7.recv()).await.unwrap().unwrap();
//! assert_eq!(row.id, 1);
//! feed.stop().await;
//! # }
//! ```
#![forbid(unsafe_code)]

mod config;
mod error;
mod feed;
#[cfg(feature = "mem")]
mod mem;
mod metrics;
mod ports;
mod relay;
mod router;
mod stamp;
#[cfg(feature = "testkit")]
pub mod testkit;

pub use config::{FeedConfig, Start};
pub use error::{ConfigError, FeedError};
pub use feed::{Feed, FeedBuilder, FeedHandle, FeedHealth};
#[cfg(feature = "mem")]
pub use mem::{MemRow, MemSource};
pub use metrics::FeedMetrics;
pub use ports::{EventSink, EventSource};
pub use relay::Relay;
pub use router::{RouterSink, TopicRouter};
pub use stamp::{Batch, RowStamp, Stamped};
