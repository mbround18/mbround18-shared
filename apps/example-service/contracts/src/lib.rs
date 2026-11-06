//! The example service's wire types, following the `mbr-contract-kit` schema-crate convention.
//!
//! With default features this crate is serde only and builds for `wasm32-unknown-unknown`
//! (`make wasm-check`). `graphql` derives `async_graphql::SimpleObject` for the types the
//! schema returns, `ts` derives `ts_rs::TS` (exported by `tests/export_bindings.rs` through
//! `mbr_contract_kit::export_ts`), and `wasm` derives `Tsify`.
//!
//! Field order and doc comments of GraphQL types are part of the committed SDL
//! (`packages/contracts/schema.graphql`): change them only together with `make schema-bless`.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod constants;

use serde::{Deserialize, Serialize};

pub use constants::{MAX_PAGE_SIZE, SESSION_COOKIE_NAME};

/// The signed-in user, as `GET /api/me` and the GraphQL `me` query return it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "graphql", derive(async_graphql::SimpleObject))]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "wasm", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct Me {
    /// `"<issuer>#<subject>"`: stable across logins.
    pub user_id: String,
    /// Email, if the provider shared one.
    pub email: Option<String>,
    /// Display name, if the provider shared one.
    pub display_name: Option<String>,
    /// Role names (`owner`, `admin`, `user`), sorted.
    pub roles: Vec<String>,
}

/// A note, echoed back by `setNote`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "graphql", derive(async_graphql::SimpleObject))]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "wasm", derive(tsify::Tsify))]
pub struct Note {
    /// The note's text.
    pub text: String,
    /// Whether it is pinned.
    pub pinned: bool,
}

/// The flags `GET /api/flags` exposes to the browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "wasm", derive(tsify::Tsify))]
pub struct PublicFlags {
    /// Whether the new checkout flow is on.
    pub new_checkout: bool,
}

/// Every exported type, as one root for `mbr_contract_kit::export_ts::<Bindings>`.
#[cfg(feature = "ts")]
pub type Bindings = (Me, Note, PublicFlags);
