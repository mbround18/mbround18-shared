//! Transactional outbox on `mbr-store-postgres`: enqueue an `Envelope` inside your own `sqlx`
//! transaction and relay it to any `Publisher` with `FOR UPDATE SKIP LOCKED`.
//!
//! Part of feature 008 (events); see `specs/008-events/spec.md`.
//!
//! # Wiring example
//!
//! ```no_run
//! use std::sync::Arc;
//!
//! use mbr_events_core::{Envelope, Event, boxed_publisher};
//! use mbr_events_outbox::{MIGRATOR, Outbox, OutboxHealth, RelayConfig, spawn_relay};
//! use mbr_testkit::{Clock, SystemClock};
//! use tokio_util::sync::CancellationToken;
//!
//! #[derive(serde::Serialize, serde::Deserialize)]
//! struct OrderPlaced { order_id: String }
//! impl Event for OrderPlaced { const SUBJECT: &'static str = "orders.placed"; }
//!
//! # async fn run(store: mbr_store_postgres::PgStore, bus: mbr_events_core::Memory)
//! #     -> Result<(), Box<dyn std::error::Error>> {
//! store.migrate_with(&MIGRATOR).await?;                   // once, at startup
//! let clock: Arc<dyn Clock> = Arc::new(SystemClock);
//! let cfg = RelayConfig::from_env()?;
//! let health = OutboxHealth::new(store.pool().clone(), cfg.backlog_threshold);
//! let shutdown = CancellationToken::new();
//! let (relay, waker) = spawn_relay(
//!     store.pool().clone(), boxed_publisher(bus), cfg, clock.clone(), shutdown.clone());
//!
//! // In a request handler: the business write and the event commit or roll back together.
//! let mut tx = store.begin().await?;
//! let env = Envelope::new(clock.as_ref(), OrderPlaced { order_id: "o-1".into() });
//! Outbox::enqueue(&mut tx, &env).await?;
//! tx.commit().await?;
//! waker.wake();                                           // optional: relay now, not next tick
//!
//! shutdown.cancel();
//! relay.await?;
//! # let _ = health;
//! # Ok(()) }
//! ```
#![forbid(unsafe_code)]

mod enqueue;
mod health;
mod relay;
mod row;

pub use enqueue::{MISSING_TABLE, Outbox};
pub use health::OutboxHealth;
pub use mbr_store_postgres::Migrator;
pub use relay::{RelayConfig, RelayReport, RelayWaker, relay_once, spawn_relay};
pub use row::{OutboxRow, OutboxState};

/// The crate's migrations (`0001_mbr_outbox.sql`).
///
/// Run with `PgStore::migrate_with(&MIGRATOR)` on a database that has no other `sqlx`
/// migrator, or copy the file into your own `migrations/` chain (as `apps/example-service`
/// does): every migrator shares `_sqlx_migrations`, so two chains that both start at version 1
/// report drift. The SQL is idempotent.
pub static MIGRATOR: Migrator = mbr_store_postgres::migrate!();

/// The outbox table name.
pub const TABLE: &str = "mbr_outbox";
