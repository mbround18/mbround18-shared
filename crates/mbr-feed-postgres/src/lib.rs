//! Postgres adapter for `mbr-feed-core`.
//!
//! - [`PgListenerHub`]: the one `LISTEN` connection of a process. Feeds wake on it, and other
//!   features (spec 036's cache invalidations) receive payloads on it, without a connection
//!   each. After a reconnect every subscriber gets [`Notice::Gap`].
//! - [`PgSource`]: reads rows after a cursor, with the database's own clock.
//! - [`notify_trigger_sql`]: a statement-level trigger that wakes listeners on insert.
//!
//! Part of spec 035; see `specs/035-pg-change-feed/spec.md` and `docs/guides/feed.md`.
//!
//! # Wiring example
//!
//! ```no_run
//! use std::sync::Arc;
//!
//! use chrono::{DateTime, Utc};
//! use mbr_feed_core::{Feed, RouterSink, RowStamp, Stamped, TopicRouter};
//! use mbr_feed_postgres::{PgListenerHub, PgSource};
//!
//! #[derive(Clone, sqlx::FromRow)]
//! struct WorldEvent { id: i64, world_id: i64, created_at: DateTime<Utc> }
//!
//! impl Stamped for WorldEvent {
//!     fn stamp(&self) -> RowStamp { RowStamp { id: self.id, at: self.created_at.into() } }
//! }
//!
//! # async fn wire(pool: sqlx::PgPool) -> Result<(), Box<dyn std::error::Error>> {
//! let hub = PgListenerHub::start(&pool).await?; // one per process
//! let source = PgSource::<WorldEvent>::builder(pool.clone(), "world_events").build()?;
//! let router = Arc::new(TopicRouter::<i64, WorldEvent>::new(256));
//! let sink = RouterSink::new(Arc::clone(&router), |e: &WorldEvent| e.world_id);
//!
//! let feed = Feed::builder("world_events", source, sink).spawn()?;
//! feed.wake_on(hub.subscribe("world_events").await?);
//! let mut world_7 = router.subscribe(7);
//! # Ok(()) }
//! ```
#![forbid(unsafe_code)]

mod error;
mod hub;
#[cfg(feature = "invalidations")]
mod invalidations;
mod source;
mod trigger;

pub use error::{Error, Result};
pub use hub::{HubHealth, LISTENER_APPLICATION_NAME, Notice, PgListenerHub};
#[cfg(feature = "invalidations")]
pub use invalidations::PgInvalidations;
pub use source::{PgSource, PgSourceBuilder};
pub use trigger::{MAX_TRIGGER_CHANNEL, install_notify_trigger, notify_trigger_sql};
