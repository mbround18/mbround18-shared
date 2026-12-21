//! rmcp integration (feature `mcp`).
//!
//! Declare a tool's scopes in its `_meta`, enforce them inside the server ([`Scoped`]) and at
//! the HTTP layer (step-up), and mount everything in one call ([`McpApp`]). Research R13, R14,
//! R17.

mod app;
mod scoped;
mod scopes;
mod stepup;

pub use app::{McpApp, McpAppBuilder};
pub use scoped::{INSUFFICIENT_SCOPE, Scoped};
pub use scopes::{
    PUBLIC_KEY, SCOPES_KEY, ToolCatalog, ToolRule, ToolScopes, mcp_public, mcp_scopes,
};
pub(crate) use stepup::StepUp;
