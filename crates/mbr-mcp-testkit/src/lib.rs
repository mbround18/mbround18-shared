//! Test kit for MCP servers built on `rmcp`.
//!
//! - [`StdioClient`]: spawns a server binary and speaks newline-delimited JSON-RPC to it over
//!   stdio, failing on any stdout line that is not JSON.
//! - [`duplex_client`]: an in-process `rmcp` client wired to a handler over `tokio::io::duplex`.
//! - [`FakeBin`] (unix): a scripted stand-in for an external binary, placed first on `PATH`.
//! - [`assert_tools_advertised`] and [`assert_tools_match_snapshot`]: the first two tests every
//!   server should have.
//! - [`example_bin::build_example`]: builds a workspace example once and returns its path.
//!
//! This crate is meant for `[dev-dependencies]` only.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod assert;
mod duplex;
mod error;
pub mod example_bin;
#[cfg(unix)]
mod fakebin;
mod stdio;

pub use assert::{
    assert_tool_list_matches_snapshot, assert_tools_advertised, assert_tools_match_snapshot,
    snapshot_json,
};
pub use duplex::duplex_client;
pub use error::{Error, Result};
#[cfg(unix)]
pub use fakebin::FakeBin;
pub use stdio::StdioClient;

/// The MCP protocol version [`StdioClient`] asks for in `initialize`.
///
/// Pinned rather than taken from `rmcp`'s latest so a bump is a visible, reviewed change;
/// `tests/protocol_version.rs` checks it is still one `rmcp` knows.
pub const PROTOCOL_VERSION: &str = "2025-06-18";

/// Environment variable that makes snapshot assertions rewrite the file instead of failing.
pub const UPDATE_SNAPSHOTS_ENV: &str = "MBR_UPDATE_SNAPSHOTS";
