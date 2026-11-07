//! Offline-sync policy core shared by the server crates and, through WASM, by
//! `@mbround18/offline` (spec 014).
//!
//! Everything here is pure: no IO, no clock, no randomness. Callers pass `now_ms` and a
//! `jitter ∈ [0, 1)` in, so the same inputs give the same answer on the server, in the
//! browser and in tests. `fixtures/policy.json` pins the behaviour for all three.
//!
//! - [`Policy::classify`] turns one HTTP attempt into a [`SendOutcome`]: done, retry, hold or
//!   rejected.
//! - [`Backoff`], [`Limiter`] (AIMD parallelism), [`Meter`] (throughput) and [`TimeoutRule`]
//!   pace retries and chunk uploads.
//! - [`ChunkPlan`], [`Crc32`], [`upload_id`] and [`UploadStatus`] describe the resumable upload
//!   protocol.
//!
//! ```
//! use mbr_offline::{Attempt, Policy, SendOutcome};
//!
//! let attempt = Attempt { status: Some(503), retry_after: Some("7".into()), ..Attempt::default() };
//! let outcome = Policy::default().classify(&attempt);
//! assert_eq!(outcome, SendOutcome::Retry { after_ms: Some(7000), network: false, reason: "503".into() });
//! ```
#![forbid(unsafe_code)]

mod backoff;
mod chunks;
mod crc;
mod error;
mod id;
mod limiter;
mod meter;
mod outcome;
mod policy;
mod retry_after;
mod timeout;
mod upload;
#[cfg(feature = "wasm")]
pub mod wasm;

pub use backoff::Backoff;
pub use chunks::ChunkPlan;
pub use crc::{Crc32, crc32, crc32_hex};
pub use error::OfflineError;
pub use id::upload_id;
pub use limiter::{Limiter, LimiterConfig};
pub use meter::Meter;
pub use outcome::{Attempt, Expect, HoldReason, Override, OverrideOutcome, SendOutcome};
pub use policy::{MAX_RETRY_DELAY_MS, Policy, PolicyBuilder};
pub use retry_after::parse_retry_after;
pub use timeout::TimeoutRule;
pub use upload::{UploadState, UploadStatus};

/// Every exported wire type, as one root for `mbr_contract_kit::export_ts`.
#[cfg(feature = "ts")]
pub type Bindings = (
    Attempt,
    SendOutcome,
    Override,
    LimiterConfig,
    ChunkPlan,
    UploadStatus,
);
