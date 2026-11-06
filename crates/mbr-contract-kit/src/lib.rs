//! The dual-target schema-crate convention for Rust types that reach TypeScript.
//!
//! A *schema crate* holds the wire types a service shares with its frontend. It is serde-only
//! by default, so it builds for `wasm32-unknown-unknown`, and opts into each adapter by feature:
//!
//! | Feature | Adds |
//! |---|---|
//! | (none) | [`Error`] / [`Result`] only; the schema crate stays serde-only and wasm32-clean |
//! | `graphql` | [`canonical_sdl`], [`sdl_hash_str`] and the 010 contract helpers re-exported |
//! | `ts` | [`export_ts`]: ts-rs output with a barrel and `constants.ts` |
//! | `wasm` | `Tsify` / `wasm_bindgen` re-exports and `json_serializer()`; `uuid/js` and `getrandom/wasm_js` on wasm32 |
//!
//! The schema crate's manifest mirrors those features:
//!
//! ```toml
//! [lib]
//! crate-type = ["rlib"]          # add "cdylib" only in the build that runs wasm-pack
//!
//! [features]
//! default = []
//! graphql = ["mbr-contract-kit/graphql", "dep:async-graphql"]
//! ts = ["mbr-contract-kit/ts", "dep:ts-rs"]
//! wasm = ["mbr-contract-kit/wasm", "dep:tsify", "dep:wasm-bindgen"]
//! ```
//!
//! and each type derives per feature:
//!
//! ```ignore
//! #[derive(serde::Serialize, serde::Deserialize)]
//! #[cfg_attr(feature = "graphql", derive(async_graphql::SimpleObject))]
//! #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
//! #[cfg_attr(feature = "wasm", derive(tsify::Tsify))]
//! pub struct Note { pub text: String, pub pinned: bool }
//! ```
//!
//! `mk/bindings.mk` wires `make bindings`, `bindings-check` and `wasm-check` around it.
#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![cfg_attr(docsrs, feature(doc_cfg))]

mod error;

#[cfg(feature = "graphql")]
mod contract;
#[cfg(feature = "ts")]
mod export_ts;
#[cfg(feature = "wasm")]
mod wasm;

pub use error::{Error, Result};

#[cfg(feature = "graphql")]
pub use contract::{
    CanonicalSdl, ContractError, assert_sdl_matches, bless_or_assert, canonical_sdl, sdl_hash,
    sdl_hash_str,
};
#[cfg(feature = "ts")]
pub use export_ts::{ExportConfig, Report, export_ts};
#[cfg(feature = "wasm")]
pub use wasm::{Tsify, json_serializer, wasm_bindgen};
