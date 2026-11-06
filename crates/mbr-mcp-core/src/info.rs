//! The `initialize` result every server returns.

use rmcp::model::{Implementation, ServerCapabilities, ServerConfig};

/// Tools capability, `serverInfo {name, version}` and `instructions`.
#[must_use]
pub fn server_info(name: &str, version: &str, instructions: &str) -> ServerConfig {
    ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
        .with_server_info(Implementation::new(name, version))
        .with_instructions(instructions)
}

/// [`server_info`](crate::info::server_info) with the calling crate's `CARGO_PKG_NAME` and
/// `CARGO_PKG_VERSION`; `name = "..."` overrides the name (examples share their crate's).
///
/// ```
/// let info = mbr_mcp_core::server_info!("Says hello.");
/// assert_eq!(info.instructions.as_deref(), Some("Says hello."));
/// let named = mbr_mcp_core::server_info!(name = "hello-mcp", "Says hello.");
/// assert_eq!(named.server_info.name, "hello-mcp");
/// ```
#[macro_export]
macro_rules! server_info {
    (name = $name:expr, $instructions:expr $(,)?) => {
        $crate::info::server_info($name, env!("CARGO_PKG_VERSION"), $instructions)
    };
    ($instructions:expr $(,)?) => {
        $crate::info::server_info(
            env!("CARGO_PKG_NAME"),
            env!("CARGO_PKG_VERSION"),
            $instructions,
        )
    };
}
