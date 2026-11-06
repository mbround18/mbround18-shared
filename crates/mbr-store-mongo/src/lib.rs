//! MongoDB adapter: TLS-enforced `MongoConfig`, typed collections, index reconciliation, `KvStore` and error classification.
//!
//! Part of feature 007 (storage); see `specs/007-storage/spec.md`.
//!
//! - [`MongoConfig`] applies the TLS rule (TLS on, or loopback, or an explicit `danger_plaintext`)
//!   and requires the URI to name a database, without ever echoing the URI.
//! - [`MongoStores`] owns one `Client` per process, pings once at connect, hands out typed
//!   collections and reports readiness through `mbr-health`.
//! - [`ensure_indexes`](MongoStores::ensure_indexes) reconciles named [`IndexSpec`]s so re-runs
//!   are no-ops.
//! - [`MongoKv`] implements the [`KvStore`] port over `{_id, value, expires_at}` documents with a
//!   TTL index and a read-side expiry filter.
//! - [`classify`] maps driver errors onto [`StoreError`].
//!
//! # Wiring example
//!
//! ```
//! use mbr_store_mongo::bson::{Document, doc};
//! use mbr_store_mongo::{IndexSpec, KvStore, MongoConfig, MongoKv, MongoStores};
//!
//! async fn demo() -> mbr_store_mongo::Result<()> {
//!     let stores = MongoStores::connect(MongoConfig::from_env()?).await?; // MONGODB_URI, TLS off loopback
//!     stores
//!         .ensure_indexes(&[
//!             IndexSpec::new("users", "email_1", doc! { "email": 1 }).unique(),
//!             MongoKv::<serde_json::Value>::ttl_index("settings"),          // expires_at_ttl
//!         ])
//!         .await?;                                                        // re-runs are no-ops
//!     // register `stores.clone()` as the hard health check "mongodb"
//!     let settings = MongoKv::<serde_json::Value>::new(&stores.collection::<Document>("settings"));
//!     settings.put("theme/42", serde_json::json!({ "dark": true }), None).await?;
//!     assert!(settings.get("theme/42").await?.is_some());
//!     Ok(())
//! }
//! # fn main() {}
//! ```
#![forbid(unsafe_code)]

pub use mbr_store_core::*;
pub use mongodb;
pub use mongodb::bson;

mod classify;
mod config;
mod index;
mod kv_store;
mod stores;

pub use classify::{ResultExt, classify};
#[cfg(feature = "clap")]
pub use config::MongoArgs;
pub use config::{DEFAULT_SERVER_SELECTION_TIMEOUT, MongoConfig};
pub use index::IndexSpec;
pub use kv_store::{KV_TTL_INDEX, MongoKv};
pub use stores::{MongoStores, READY_TIMEOUT};
