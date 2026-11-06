//! Mount rmcp streamable-HTTP MCP services into an axum app with hardened defaults.
//!
//! [`MountTable`] puts one `StreamableHttpService` per path, rejects duplicate paths at
//! startup, and refuses to build a router without an auth layer unless
//! [`HttpConfig::allow_unauthenticated`] is called. `Host` validation is loopback-only by
//! default. [`layers::bearer_auth`] is a constant-time bearer check; inside a tool,
//! [`identity_from_context`] and [`Tokens`] read the caller's identity or token.
//!
//! ```no_run
//! use mbr_mcp_http::{HttpConfig, Layers, MountTable, layers::bearer_auth};
//! # #[derive(Clone)] struct Docs; impl rmcp::ServerHandler for Docs {}
//! # #[derive(Clone)] struct Ops; impl rmcp::ServerHandler for Ops {}
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let token = mbr_config::env::secret("MYAPP_MCP_TOKEN")?; // or MYAPP_MCP_TOKEN_FILE
//! let mcp = MountTable::new(HttpConfig::default().allowed_hosts(["mcp.example.com"]))
//!     .add("/mcp/docs", || Docs)?
//!     .layers(Layers { auth: Some(bearer_auth(token)), ..Layers::default() })
//!     .into_router()?;
//! let app = axum::Router::new().merge(mcp); // then mbr_server::serve(listener, app, ..)
//! # let _ = (app, Ops); Ok(()) }
//! ```
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod config;
mod context;
mod error;
pub mod layers;
mod mount;
mod tokens;

pub use config::{DEFAULT_BODY_LIMIT, HttpConfig};
pub use context::{bearer_from_parts, identity_from_context};
pub use error::{Error, Result};
pub use layers::{AuthLayer, BearerToken, Layers};
pub use mount::MountTable;
pub use tokens::{BearerFromRequest, FixedToken, Tokens};
