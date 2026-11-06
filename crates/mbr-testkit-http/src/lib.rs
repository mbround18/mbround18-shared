//! HTTP test helpers for axum services: in-memory [`oneshot`] requests with typed JSON helpers,
//! a real-port [`spawn`] for clients that need a socket, and [`capture_logs`] for asserting on
//! `tracing` output.
//!
//! This is a **dev-dependency crate**. It re-exports everything in [`mbr_testkit`] so tests need
//! a single import.
//!
//! ```
//! use axum::{Json, Router, routing::post};
//! use mbr_testkit_http::{send_json, spawn};
//! use serde_json::{Value, json};
//!
//! async fn echo(Json(v): Json<Value>) -> Json<Value> { Json(v) }
//!
//! # tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
//! let app = Router::new().route("/echo", post(echo));
//! let (status, body): (http::StatusCode, Value) =
//!     send_json(&app, "POST", "/echo", &json!({"a": 1})).await;
//! assert_eq!(status, 200);
//! assert_eq!(body["a"], 1);
//!
//! let server = spawn(app).await;               // 127.0.0.1:<random>, for real clients
//! assert!(server.url("/echo").starts_with("http://127.0.0.1:"));
//! server.shutdown().await;
//! # });
//! ```
//!
//! [`spawn`] here is a minimal `axum::serve` loop. For a test that depends on the production
//! loop's behaviour (graceful drain, header read timeout, `ConnectInfo`, readiness flip, TLS),
//! use `mbr_server::spawn` from the `mbr-server` crate instead; it returns the same shape of
//! handle (`addr`, `url`, `shutdown`).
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
