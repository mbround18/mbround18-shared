//! Runtime feature flags without a redeploy.
//!
//! A [`FlagStore<F>`] holds one typed snapshot of your flags struct. Sources ([`MemSource`],
//! [`FileSource`], [`EnvSource`]) are loaded in order, later winning per flag; `reload()`
//! swaps the snapshot only when every source loads. With `watch`, a changed flag file reloads
//! by itself; with `axum`, handlers read one snapshot per request.
//!
//! # Wiring example
//!
//! ```
//! use mbr_flags::{EnvSource, FlagStore, MemSource, impl_flags};
//! use serde::{Deserialize, Serialize};
//!
//! #[derive(Default, Serialize, Deserialize)]
//! #[serde(default)]
//! struct MyFlags {
//!     new_checkout: bool,
//!     retries: i64,
//! }
//! impl_flags!(MyFlags);
//!
//! # tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(async {
//! let seed = MemSource::new();
//! seed.set("retries", 3_i64);
//! let store = FlagStore::<MyFlags>::builder()
//!     .source(seed.clone())
//!     .source(EnvSource::for_flags_with::<MyFlags>(std::collections::HashMap::new()))
//!     .finish()
//!     .await?;
//! assert_eq!(store.snapshot().retries, 3);
//!
//! seed.set("new_checkout", true);
//! assert_eq!(store.reload().await?, vec!["new_checkout"]);
//! assert!(store.snapshot().new_checkout);
//! # Ok::<(), mbr_flags::FlagsError>(())
//! # }).unwrap();
//! ```
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod error;
mod flags;
mod scope;
mod source;
mod store;

#[cfg(feature = "axum")]
pub mod axum;
pub mod testkit;

pub use error::{FlagsError, Result};
pub use flags::{FlagKind, FlagValue, Flags, Partial, changed_fields, field_kinds, merge};
pub use scope::{NoOverrides, ScopeOverrides};
pub use source::{EnvSource, FileSource, FlagsSource, MemSource};
pub use store::{FlagStore, FlagStoreBuilder};
