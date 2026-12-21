//! The `@mcp` mark (research R1).

/// The directive definition, for SDL written by hand.
pub const MCP_DIRECTIVE_SDL: &str =
    "directive @mcp(scope: String!, writes: String) on FIELD_DEFINITION";

/// The directive's name in SDL.
pub(crate) const NAME: &str = "mcp";

#[cfg(feature = "async-graphql")]
#[allow(
    non_camel_case_types,
    missing_docs,
    unreachable_pub,
    clippy::needless_pass_by_value
)]
mod type_directive {
    /// Marks a query or mutation field as an MCP tool:
    /// `#[graphql(directive = mcp::apply("lore:read".into(), None))]`. `writes` says what a
    /// mutation changes, for the tool's description.
    #[async_graphql::TypeDirective(location = "FieldDefinition")]
    pub fn mcp(scope: String, writes: Option<String>) {}
}

#[cfg(feature = "async-graphql")]
pub use type_directive::mcp;
