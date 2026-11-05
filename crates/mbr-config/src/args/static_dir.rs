use std::path::PathBuf;

use serde::Serialize;

use crate::types::{DEFAULT_STATIC_DIR, StaticDirConfig};
use crate::{ConfigError, FileReader, Result, StdFs};

/// `--static-dir` (`STATIC_DIR`).
#[derive(clap::Args, Clone, Debug, Default, Serialize)]
#[command(next_help_heading = "Static files")]
pub struct StaticDirArgs {
    /// Directory containing the built frontend (index.html) [default: ./dist]
    #[arg(long, env = "STATIC_DIR", value_name = "PATH")]
    #[serde(rename = "dir", skip_serializing_if = "Option::is_none")]
    pub static_dir: Option<PathBuf>,
}

impl StaticDirArgs {
    /// The directory with the default applied.
    #[must_use]
    pub fn dir(&self) -> PathBuf {
        self.static_dir
            .clone()
            .unwrap_or_else(|| PathBuf::from(DEFAULT_STATIC_DIR))
    }

    /// Check `<dir>/index.html` is readable through `fs` and return the config.
    ///
    /// # Errors
    /// `Invalid { field: "static_dir", .. }` when `index.html` is missing.
    pub fn resolve(&self, fs: &impl FileReader) -> Result<StaticDirConfig> {
        let dir = self.dir();
        let index = dir.join("index.html");
        fs.read_to_string(&index).map_err(|e| {
            ConfigError::invalid("static_dir", format!("{} not found ({e})", index.display()))
        })?;
        Ok(StaticDirConfig { dir })
    }

    /// [`Self::resolve`] against the real filesystem.
    ///
    /// # Errors
    /// As [`Self::resolve`].
    pub fn resolve_std(&self) -> Result<StaticDirConfig> {
        self.resolve(&StdFs)
    }
}
