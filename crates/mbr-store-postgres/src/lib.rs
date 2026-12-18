//! sqlx Postgres (and SQLite) adapter: hardened pool, error classification, advisory locks, keyset paging and a `SKIP LOCKED` job queue.
//!
//! Part of feature 007 (storage); see `specs/007-storage/spec.md`.
//!
//! With default features off only the re-exports of `mbr-store-core`, [`classify`] and the
//! migration macros compile. Feature `postgres` adds [`PgStore`]; feature `sqlite` adds
//! [`SqliteStore`]; feature `testkit` adds [`SchemaHarness`]. [`paging::fetch_page`] works on
//! both drivers; [`lock`] and [`jobs`] are Postgres-only.
//!
//! # Wiring example
//!
//! ```
//! // build.rs: `fn main() { mbr_store_postgres::migrations_build_script!(); }`
//! // src/db.rs: `pub static MIGRATOR: Migrator = migrate!();` then `.migrator(&MIGRATOR)` below.
//! # #[cfg(feature = "postgres")]
//! async fn connect(cfg: mbr_config::types::DatabaseConfig) -> mbr_store_postgres::Result<mbr_store_postgres::PgStore> {
//!     use mbr_store_postgres::{PgStore, ResultExt as _};
//!     let db = PgStore::builder(cfg)
//!         .ready_timeout(std::time::Duration::from_secs(2)) // HealthCheck budget; register `db.clone()` as hard
//!         .connect()                                        // TLS off loopback, SET ROLE proven, first connection acquired
//!         .await?;
//!     let (one,): (i64,) = mbr_store_postgres::sqlx::query_as("SELECT 1::bigint")
//!         .fetch_one(db.pool())
//!         .await
//!         .classify()?;                                     // sqlx::Error → StoreError → ApiError 404/409/503
//!     assert_eq!(one, 1);
//!     Ok(db)
//! }
//! # fn main() {}
//! ```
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
#[cfg(feature = "postgres")]
pub mod rls;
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
