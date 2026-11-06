//! Transport-agnostic events core: the `Event`/`Envelope` contract, the `Publisher` and
//! `Subscriber` ports, the `ConsumerLoop` and (behind `mem`) an in-memory bus.
//!
//! Part of feature 008 (events); see `specs/008-events/spec.md`.
//!
//! # Wiring example
//!
//! Publish a typed event on the in-memory bus (feature `mem`) and consume it with a
//! `ConsumerLoop`; swap `Memory` for `mbr_events_nats::NatsBus` and nothing else changes.
//!
#![cfg_attr(feature = "mem", doc = "```")]
#![cfg_attr(not(feature = "mem"), doc = "```ignore")]
//! use std::sync::Arc;
//!
//! use mbr_events_core::{
//!     ConsumerLoop, ConsumerSpec, Envelope, Event, HandlerContext, HandlerError, Memory,
//!     Outcome, Publisher as _,
//! };
//! use mbr_health::Readiness;
//! use mbr_testkit::FakeClock;
//! use tokio_util::sync::CancellationToken;
//!
//! #[derive(serde::Serialize, serde::Deserialize)]
//! struct OrderPlaced { order_id: String }
//! impl Event for OrderPlaced { const SUBJECT: &'static str = "orders.placed"; }
//!
//! # #[tokio::main(flavor = "current_thread")]
//! # async fn main() -> mbr_events_core::Result<()> {
//! let clock = FakeClock::epoch();
//! let bus = Memory::new(clock.clone());
//! let readiness = Readiness::flags(&["consumer:mailer"]);
//! let spec = ConsumerSpec::builder("ORDERS", "mailer").filter("orders.placed").finish()?;
//! let shutdown = CancellationToken::new();
//! let worker = ConsumerLoop::builder()
//!     .bus(bus.clone())
//!     .spec(spec)
//!     .handler(|env: Envelope<OrderPlaced>, _ctx: HandlerContext| async move {
//!         println!("mail for order {}", env.payload.order_id);
//!         Ok::<_, HandlerError>(Outcome::Ack)          // or Err(HandlerError::Retry(..))
//!     })
//!     .readiness(readiness.clone())                    // flips `consumer:mailer` while subscribed
//!     .clock(Arc::new(clock.clone()))
//!     .finish();
//! let token = shutdown.clone();
//! let task = tokio::spawn(async move { worker.run(token.cancelled()).await });
//!
//! while !readiness.get("consumer:mailer") { tokio::task::yield_now().await; }
//! bus.publish(&Envelope::new(&clock, OrderPlaced { order_id: "o-1".into() })).await?;
//! while bus.acks().is_empty() { tokio::task::yield_now().await; }
//!
//! shutdown.cancel();
//! task.await.expect("join")?;
//! # Ok(()) }
//! ```
#![forbid(unsafe_code)]

mod backoff;
pub mod consumer;
mod delivery;
mod dyn_bus;
mod error;
mod event;
pub mod headers;
#[cfg(feature = "mem")]
pub mod mem;
mod ports;
pub mod subject;

pub use backoff::{Backoff, DEFAULT_BACKOFF};
pub use consumer::{ConsumerLoop, ConsumerLoopBuilder, ConsumerSpec, ConsumerSpecBuilder};
pub use delivery::{AckHandle, Acker, Delivery, Handler, HandlerContext, Outcome, RawDelivery};
pub use dyn_bus::{DynBus, DynPublisher, boxed_bus, boxed_publisher};
pub use error::{BoxError, EventsError, HandlerError, Result};
pub use event::{Codec, Envelope, Event, RawEnvelope, format_rfc3339, millis, uuid_v7_at};
pub use headers::HeaderMap;
#[cfg(feature = "mem")]
pub use mem::{AckEvent, AckKind, Memory};
pub use ports::{
    Deliveries, Published, Publisher, RawDeliveries, Receipt, SubscribeSpec, Subscriber,
};
