//! sqlx Postgres (and SQLite) adapter: hardened pool, error classification, advisory locks, keyset paging and a `SKIP LOCKED` job queue.
//!
//! Part of feature 007 (storage); see `specs/007-storage/spec.md`.
//!
//! With default features off only the re-exports of `mbr-store-core`, [`classify`] and the
//! migration macros compile. Feature `postgres` adds [`PgStore`]; feature `sqlite` adds
//! [`SqliteStore`]; feature `testkit` adds [`SchemaHarness`]. [`paging::fetch_page`] works on
//! both drivers; [`lock`] and [`jobs`] are Postgres-only.
#![forbid(unsafe_code)]

pub use mbr_store_core::*;
pub use sqlx;
pub use sqlx::migrate::Migrator;

mod classify;
mod macros;

#[cfg(feature = "postgres")]
pub mod jobs;
#[cfg(feature = "postgres")]
pub mod lock;
#[cfg(feature = "postgres")]
mod options;
#[cfg(any(feature = "postgres", feature = "sqlite"))]
pub mod paging;
#[cfg(feature = "postgres")]
mod pg;
#[cfg(all(feature = "postgres", feature = "testkit"))]
mod schema_harness;
#[cfg(feature = "sqlite")]
mod sqlite;
#[cfg(feature = "postgres")]
mod tls;

pub use classify::{ResultExt, classify, classify_migrate};
#[cfg(feature = "postgres")]
pub use options::{DEFAULT_LIMIT, DEFAULT_MAX_LIMIT, DEFAULT_READY_TIMEOUT, PgStoreBuilder};
#[cfg(feature = "postgres")]
pub use pg::PgStore;
#[cfg(all(feature = "postgres", feature = "testkit"))]
pub use schema_harness::SchemaHarness;
#[cfg(feature = "sqlite")]
pub use sqlite::SqliteStore;

/// Snake-case variant name used in health messages (`"postgres: unavailable"`).
#[cfg(any(feature = "postgres", feature = "sqlite"))]
pub(crate) const fn kind_name(e: &StoreError) -> &'static str {
    match e {
        StoreError::Conflict { .. } => "conflict",
        StoreError::NotFound => "not_found",
        StoreError::Unavailable(_) => "unavailable",
        StoreError::InvalidCursor => "invalid_cursor",
        StoreError::MigrationDrift { .. } => "migration_drift",
        StoreError::Config(_) => "config",
        _ => "other",
    }
}
