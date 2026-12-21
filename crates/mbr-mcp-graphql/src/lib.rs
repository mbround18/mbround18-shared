//! MCP tools generated from a GraphQL schema (spec 034).
//!
//! Mark query and mutation fields with `@mcp(scope: "…", writes: "…")`. [`McpSurface`] reads the
//! marks from the schema's SDL and builds one tool per field: the field's description, an input
//! schema from its arguments, a default selection set, and read-only annotations on queries.
//! [`GraphQlToolServer`] serves them over rmcp and runs each call as the matching GraphQL
//! operation through a [`ToolExecutor`], so results equal the API's.
//!
//! | Feature | Adds |
//! |---|---|
//! | `async-graphql` | the `mcp` type directive, `McpSurface::from_schema`, `SchemaExecutor` |
//! | `otel` | counters `mbr_mcp_graphql.calls` and `mbr_mcp_graphql.denials` |
//! | `auth-server` | `auth::GrantFilter`, `auth::McpAppGraphQl` for spec 033's `McpApp` |
//! | `testkit` | `testkit::assert_tool_matches_request` |
#![forbid(unsafe_code)]
#![cfg_attr(docsrs, feature(doc_cfg))]

#[cfg(feature = "auth-server")]
pub mod auth;
mod classify;
mod directive;
mod document;
mod error;
mod executor;
mod filter;
mod input;
mod metrics;
mod output;
mod sdl;
mod selection;
mod server;
mod surface;
#[cfg(feature = "testkit")]
pub mod testkit;

pub use classify::{Classification, Finding};
pub use directive::MCP_DIRECTIVE_SDL;
#[cfg(feature = "async-graphql")]
pub use directive::mcp;
pub use error::{CallError, Problem, SurfaceError};
#[cfg(feature = "async-graphql")]
pub use executor::SchemaExecutor;
pub use executor::{ExecResult, FnExecutor, GraphQlError, ToolCall, ToolExecutor};
pub use filter::{AllowAll, ScopeFilter, ToolFilter};
pub use server::{DEFAULT_MAX_BYTES, GraphQlToolServer};
pub use surface::{
    ArgSpec, GraphQlTool, McpSurface, Operation, SCOPES_META_KEY, Shape, SurfaceBuilder,
};

#[cfg(all(doctest, feature = "async-graphql"))]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
