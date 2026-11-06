//! HTTP test helpers for axum services: in-memory [`oneshot`] requests with typed JSON helpers,
//! a real-port [`spawn`] for clients that need a socket, and [`capture_logs`] for asserting on
//! `tracing` output.
//!
//! This is a **dev-dependency crate**. It re-exports everything in [`mbr_testkit`] so tests need
//! a single import.
//!
//! Ergonomic `unwrap`/`expect`/`panic!` are allowed here on purpose: a test helper that fails
//! must fail loudly with a readable message (`specs/003-errors-health-testkit/contracts/testkit-api.md`).
#![forbid(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::missing_panics_doc
)]

mod logs;
mod oneshot;
mod spawn;

pub use mbr_testkit::*;

pub use logs::{CapturedEvent, LogCapture, capture_logs};
pub use oneshot::{
    MAX_BODY_BYTES, RequestBuilderExt, get_bytes, get_json, oneshot, request, send, send_json,
    send_raw,
};
pub use spawn::{ServerHandle, spawn, spawn_with};
