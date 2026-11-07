//! `Idempotency-Key` handling for Axum/Tower services: store the first response, replay it to
//! retries.
//!
//! [`IdempotencyLayer`] claims `(principal, key)` in an [`IdempotencyStore`] before the handler
//! runs. A retry of the same request gets the stored status, `content-type`/`location`/`etag`
//! and body back with `Idempotent-Replayed: true`; a retry while the first is still running gets
//! 409 `idempotency-in-progress` with `Retry-After: 1`; the same key on a different request gets
//! 422 `idempotency-key-reused`. 5xx, 401, 403, 408, 409, 425, 429 and handler errors are not
//! stored, so the retry runs the handler again. Problem codes are in [`codes`].
//!
//! Stores: [`MemIdempotencyStore`] (always) and `PgIdempotencyStore` (feature `postgres`, with
//! `MIGRATOR` and the natural-key helper `idempotent_insert`). Feature `auth` keys records by
//! `mbr_auth_axum::CurrentPrincipal`; without it every caller is `anonymous`.
//!
//! Part of feature 014 (offline sync); see `specs/014-offline-sync/contracts/idempotency.md`.
//!
//! # Wiring example
//!
//! ```
//! use axum::{Router, routing::post};
//! use mbr_idempotency::{IdempotencyLayer, MemIdempotencyStore};
//!
//! async fn create_note() -> &'static str { "created" }
//!
//! let app: Router = Router::new()
//!     .route("/api/notes", post(create_note))
//!     // Inside the auth layer (so `CurrentPrincipal` is set), outside the handlers.
//!     .layer(IdempotencyLayer::new(MemIdempotencyStore::default()));
//! ```
#![forbid(unsafe_code)]

#[cfg(feature = "postgres")]
mod create;
mod error;
mod fingerprint;
mod key;
mod layer;
mod mem;
mod metrics;
#[cfg(feature = "postgres")]
mod pg;
mod record;
mod store;

#[cfg(feature = "postgres")]
pub use create::{Created, idempotent_insert};
pub use error::{IdempotencyError, Result, codes};
pub use fingerprint::Fingerprint;
pub use key::{IdempotencyKey, MAX_KEY_LEN, RecordKey};
pub use layer::{
    ANONYMOUS, DEFAULT_LEASE, DEFAULT_MAX_BODY, DEFAULT_TTL, IDEMPOTENCY_KEY, IDEMPOTENT_REPLAYED,
    Idempotency, IdempotencyLayer,
};
#[cfg(feature = "postgres")]
pub use mbr_store_postgres::Migrator;
pub use mem::MemIdempotencyStore;
pub use metrics::{IdempotencyMetrics, REPLAY_TOTAL};
#[cfg(feature = "postgres")]
pub use pg::{MIGRATOR, PgIdempotencyStore, TABLE};
pub use record::{Claim, REPLAYED_HEADERS, Record, RecordState, StoredResponse, is_storable};
pub use store::IdempotencyStore;
