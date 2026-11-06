//! Transport-agnostic events core: the `Event`/`Envelope` contract, the `Publisher` and
//! `Subscriber` ports, the `ConsumerLoop` and (behind `mem`) an in-memory bus.
//!
//! Part of feature 008 (events); see `specs/008-events/spec.md`.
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
