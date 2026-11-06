//! Merge MCP server entries into Claude, Gemini and Copilot config files.
//!
//! [`install`] sets `mcpServers[name] = {command, args, env}` in the [`Target`]'s config file
//! and [`uninstall`] removes it. Every other key keeps its value, its position and the file's
//! indentation, so an install followed by an uninstall gives back the original bytes. A file
//! that is not a JSON object is reported as [`Error::Config`] and never written. Writes go to
//! a temp sibling, are `fsync`ed and renamed over the target, keeping the existing mode.
//! Repeating an install is [`Changed::Unchanged`] and does not touch the file.
//!
//! Feature `cli` builds the `mbr-mcp-install` binary that `mk/mcp.mk` calls.
//!
//! # Wiring example
//!
//! ```no_run
//! use mbr_mcp_install::{Entry, Target, install};
//!
//! # fn main() -> mbr_mcp_install::Result<()> {
//! let entry = Entry::new("dockerops", "dockerops-mcp");
//! for target in [Target::Claude, Target::Gemini] {
//!     println!("{target}: {:?}", install(&entry, target)?);
//! }
//! # Ok(())
//! # }
//! ```
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod entry;
mod error;
mod merge;

pub use entry::{Changed, Entry, Target};
pub use error::{Error, Result};
pub use merge::{install, install_at, uninstall, uninstall_at};
