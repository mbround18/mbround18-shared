//! Conformance suites and deterministic helpers for `mbr-events` adapters: `publisher_suite`,
//! `subscriber_suite`, `consumer_loop_suite`, `outbox_suite`, `ScriptedHandler`, `ReplayLog`.
//!
//! Part of feature 008 (events); see `specs/008-events/spec.md`. Test helpers fail loudly on
//! purpose, so `unwrap`/`expect`/`panic!` are allowed here.
#![forbid(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::missing_panics_doc
)]

pub mod capture;
#[cfg(feature = "integration")]
pub mod containers;
pub mod events;
pub mod memory_support;
#[cfg(feature = "integration")]
pub mod nats_support;
pub mod publisher_suite;
pub mod replay;
pub mod scripted;
pub mod subscriber_suite;
pub mod util;

pub use capture::{CapturedEvent, CapturedSpan, TracingCapture, tracing_capture};
pub use publisher_suite::{PublishedInspector, publisher_suite};
pub use replay::ReplayLog;
pub use scripted::{ScriptedHandler, Step};
pub use subscriber_suite::{Redeliver, subscriber_suite};
