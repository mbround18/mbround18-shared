//! Parameters most tools share, and resolving a `cwd` argument.
//!
//! The structs carry `//` comments rather than doc comments on purpose: `schemars` turns doc
//! comments into `description` keys, and these fields would repeat them in every tool. Each
//! server describes them once in its instructions instead.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use schemars::JsonSchema;
use serde::Deserialize;

use crate::{Error, Result};

/// Just a working directory.
#[derive(Debug, Default, Clone, Deserialize, JsonSchema)]
#[serde(default)]
#[schemars(transform = drop_description)]
#[allow(missing_docs)]
pub struct CwdParam {
    // Directory to run in; `~` expands to `$HOME`. Defaults to the server's cwd.
    pub cwd: Option<String>,
}

/// Working directory, timeout and output budget; `#[serde(flatten)]` it into a tool's params.
#[derive(Debug, Default, Clone, Deserialize, JsonSchema)]
#[serde(default)]
#[schemars(transform = drop_description)]
#[allow(missing_docs)]
pub struct EngineParams {
    // Directory to run in; `~` expands to `$HOME`.
    pub cwd: Option<String>,
    // Seconds before the work is abandoned.
    pub timeout_seconds: Option<u64>,
    // Output ceiling in bytes; resolve with `Budget::resolve`.
    pub max_bytes: Option<usize>,
}

impl EngineParams {
    /// `timeout_seconds`, or `default` when unset.
    #[must_use]
    pub fn timeout_or(&self, default: Duration) -> Duration {
        self.timeout_seconds.map_or(default, Duration::from_secs)
    }
}

/// The directory a request should run in: `None` is the process cwd; a leading `~` expands to
/// `$HOME`.
///
/// # Errors
///
/// [`Error::NotADirectory`] if the path is not an existing directory;
/// [`Error::InvalidRequest`] if the process cwd cannot be read.
pub fn resolve_cwd(cwd: Option<&str>) -> Result<PathBuf> {
    let Some(raw) = cwd else {
        return std::env::current_dir().map_err(|e| Error::InvalidRequest {
            detail: format!("cannot read the server's working directory: {e}"),
        });
    };
    let path = expand_home(raw);
    if path.is_dir() {
        Ok(path)
    } else {
        Err(Error::NotADirectory { path })
    }
}

fn expand_home(raw: &str) -> PathBuf {
    let home = || std::env::var_os("HOME").map(PathBuf::from);
    if raw == "~" {
        return home().unwrap_or_else(|| PathBuf::from(raw));
    }
    if let Some(rest) = raw.strip_prefix("~/")
        && let Some(home) = home()
    {
        return home.join(rest);
    }
    Path::new(raw).to_path_buf()
}

// A struct's doc comment becomes the schema's root `description`, which `#[serde(flatten)]`
// carries into the parent tool's schema; these structs keep rustdoc but stay silent there.
fn drop_description(schema: &mut schemars::Schema) {
    schema.remove("description");
}
