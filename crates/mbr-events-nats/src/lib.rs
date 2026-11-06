//! NATS `JetStream` adapter for `mbr-events-core`: TLS-by-default `ConnectionManager`, `NatsBus`
//! publisher and durable pull consumers, `ConsumerLoop` wiring, `ensure_stream`, KV leases and
//! switches.
//!
//! Part of feature 008 (events); see `specs/008-events/spec.md`.
//!
//! # Wiring example
//!
//! ```no_run
//! use std::sync::Arc;
//!
//! use mbr_events_core::{Publisher as _, SubscribeSpec, Subscriber as _};
//! use mbr_events_nats::{Bus, NatsConfig, StreamSpec};
//! use mbr_testkit::SystemClock;
//!
//! # async fn run() -> mbr_events_core::Result<()> {
//! // NATS_URL, NATS_CREDS_FILE, ... come from the environment; without NATS_URL a debug
//! // build falls back to the in-memory bus.
//! let bus = Bus::from_env(Arc::new(SystemClock)).await?;
//! if let Bus::Nats(nats) = &bus {
//!     nats.ensure_stream(&StreamSpec::new("ORDERS", ["orders.>"])).await?;
//! }
//! let mut deliveries = bus
//!     .subscribe_raw(SubscribeSpec::new("ORDERS", "billing").filter("orders.created"))
//!     .await?;
//! # let _ = &mut deliveries;
//! # Ok(())
//! # }
//! # fn main() {}
//! ```
#![forbid(unsafe_code)]

pub mod bus;
pub mod config;
pub mod connection;
mod consumer;
pub mod credentials;
mod error;
pub mod headers;
pub mod kv;
pub mod stream;

pub use bus::{Bus, Choice, NatsBus, choose};
#[cfg(feature = "clap")]
pub use config::NatsArgs;
pub use config::NatsConfig;
pub use connection::{ConnState, ConnectionManager, reconnect_delay};
pub use credentials::CredentialSpec;
#[cfg(feature = "mem")]
pub use kv::MemoryKv;
pub use kv::{Entry, JetStreamKv, Kv, Lease, LeaseLost, Switches, ensure_kv};
pub use stream::{Retention, Storage, StreamInfo, StreamSpec, ensure_stream};

/// The consumer-loop types from `mbr-events-core`, re-exported so adopters wiring
/// [`NatsBus::consumer_loop`] need not depend on the core crate directly.
pub use mbr_events_core::{ConsumerLoop, ConsumerLoopBuilder, ConsumerSpec, ConsumerSpecBuilder};

/// Re-export so adopters can name `JetStream` types without a direct dependency.
pub use async_nats;
