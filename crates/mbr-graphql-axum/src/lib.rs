//! async-graphql on axum with hardened defaults.
//!
//! - `POST`/`GET <path>`: batch execution on a spawned task, WebSocket subscriptions with a
//!   `connection_init` hook (rejection closes with `4403`), `GraphiQL` when enabled.
//! - Depth and complexity limits from `GRAPHQL_MAX_DEPTH` / `GRAPHQL_MAX_COMPLEXITY`;
//!   introspection off in release builds unless `GRAPHQL_INTROSPECTION=true`.
//! - Every error carries an upper-case `extensions.code`; unclassified errors become
//!   `"internal error"` / `INTERNAL` and are logged once.
//! - [`RequestContext`] copies request data (request id, principal, flags) into each operation.
//! - Feature `contract`: canonical SDL, drift assertions and the build-time hash (no axum; wasm).
//!
#![cfg_attr(
    feature = "axum",
    doc = r#"
```
use async_graphql::{EmptyMutation, EmptySubscription, Object, Schema};
use mbr_graphql_axum::{GraphqlApp, GraphqlLimits};

struct Query;
#[Object]
impl Query {
    async fn ping(&self) -> &'static str { "pong" }
}

# fn main() -> Result<(), mbr_graphql_axum::GraphqlError> {
let app = GraphqlApp::builder(Schema::build(Query, EmptyMutation, EmptySubscription))
    .limits(GraphqlLimits::default())
    .introspection(false)
    .finish()?;
assert!(app.sdl().contains("ping: String!"));
let router: axum::Router = app.router();
# let _ = router;
# Ok(())
# }
```
"#
)]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod error;
pub mod export;
mod fs;

#[cfg(feature = "axum")]
mod app;
#[cfg(feature = "axum")]
mod classify;
#[cfg(feature = "axum")]
mod context;
#[cfg(feature = "flags")]
mod flags;
#[cfg(feature = "axum")]
mod handlers;
#[cfg(feature = "axum")]
mod introspection;
#[cfg(feature = "axum")]
mod limits;
#[cfg(feature = "axum")]
mod toggles;

#[cfg(feature = "contract")]
pub mod build;
#[cfg(feature = "contract")]
pub mod contract;

pub use error::{GraphqlError, Result};

#[cfg(feature = "axum")]
pub use app::{GraphqlApp, GraphqlAppBuilder};
#[cfg(feature = "axum")]
pub use context::{
    AcceptAll, ConnectionInitError, ConnectionInitHook, DefaultContext, RequestCache,
    RequestContext,
};
#[cfg(feature = "axum")]
pub use handlers::schema_hash::X_CONTRACT_HASH;
#[cfg(feature = "axum")]
pub use limits::GraphqlLimits;
