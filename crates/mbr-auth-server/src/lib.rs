//! An OAuth 2.1 authorisation server for MCP services (MCP authorization, revision
//! 2025-11-25), with scopes enforced in rmcp tools, axum routes and GraphQL fields.
//!
//! The core is HTTP-free: [`AuthorizationServer`] over two ports, [`GrantStore`] and
//! [`Consent`]. Features add the rest:
//!
//! | Feature | Adds |
//! |---|---|
//! | `axum` | the OAuth router, `GrantIdentity` extractor, `bearer` / `optional_bearer` / `require_scope` layers |
//! | `client-metadata` | client ID metadata documents, fetched with a guarded client |
//! | `mcp` | `mcp_scopes` / `mcp_public`, `Scoped<S>`, the step-up check and `McpApp` |
//! | `graphql` | `GrantContext` and `ScopeGuard` |
//! | `mem` | [`MemGrantStore`] |
//! | `otel` | counters on the global meter |
//!
//! The README shows both wiring paths: `McpApp` in under 25 lines, and the bearer layer,
//! protected-resource metadata and an `mbr-mcp-http` mount by hand. Both compile as doctests.
#![forbid(unsafe_code)]
#![cfg_attr(docsrs, feature(doc_cfg))]

pub mod consent;
pub mod error;
mod metrics;
pub mod model;
pub mod redirect;
pub mod scopes;
mod server;
pub mod store;

#[cfg(feature = "client-metadata")]
mod client_metadata;
#[cfg(feature = "graphql")]
pub mod graphql;
#[cfg(feature = "axum")]
pub mod http;
#[cfg(feature = "mcp")]
pub mod mcp;
#[cfg(feature = "mem")]
mod mem;

#[cfg(all(doctest, feature = "mcp", feature = "mem"))]
#[doc = include_str!("../README.md")]
#[doc = include_str!("../llms.md")]
struct ReadmeDoctests;

pub use consent::{Consent, ConsentRequest, Decision, ScopeLine};
pub use error::{AuthzError, Result};
#[cfg(feature = "mem")]
pub use mem::MemGrantStore;
pub use model::{
    AuthorizationRequest, Client, ClientKind, Code, EndReason, Grant, GrantIdentity, GrantSummary,
    TokenKind, TokenRecord,
};
pub use scopes::{Scope, ScopeCatalog, ScopeSet};
pub use server::{
    AuthorizationServer, AuthorizationServerBuilder, AuthorizeOutcome, AuthorizeParams,
    ClientRegistration, CodeExchange, RefreshRequest, Registration, TokenResponse,
};
pub use store::{CodeTake, GrantStore, Rotation, SweepPolicy, SweepReport};
