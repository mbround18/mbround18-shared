//! [`Entry`], [`Target`] and [`Changed`].

use std::{
    collections::BTreeMap,
    fmt,
    path::{Path, PathBuf},
    str::FromStr,
};

use mbr_config::Lookup;
use serde::Serialize;

use crate::{Error, Result};

/// One `mcpServers` record. Serialises as `{"command", "args", "env"}`; `name` is the key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Entry {
    /// Key under `mcpServers`.
    #[serde(skip)]
    pub name: String,
    /// Program the assistant launches (usually a binary on `PATH`).
    pub command: String,
    /// Arguments, always written (possibly `[]`).
    pub args: Vec<String>,
    /// Environment for the server process, always written (possibly `{}`).
    pub env: BTreeMap<String, String>,
}

impl Entry {
    /// An entry with no arguments and no environment.
    pub fn new(name: impl Into<String>, command: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            command: command.into(),
            args: Vec::new(),
            env: BTreeMap::new(),
        }
    }
}

/// An assistant whose config file holds a top-level `mcpServers` object.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    /// Claude Code: `~/.claude.json`.
    Claude,
    /// Gemini CLI: `~/.gemini/settings.json`.
    Gemini,
    /// GitHub Copilot: `~/.github/copilot/mcp.json`.
    Copilot,
}

impl Target {
    /// Every target, in documentation order.
    pub const ALL: [Self; 3] = [Self::Claude, Self::Gemini, Self::Copilot];

    /// Lower-case name, as accepted by [`FromStr`].
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Gemini => "gemini",
            Self::Copilot => "copilot",
        }
    }

    /// The config file under `home`.
    #[must_use]
    pub fn default_path(self, home: &Path) -> PathBuf {
        match self {
            Self::Claude => home.join(".claude.json"),
            Self::Gemini => home.join(".gemini").join("settings.json"),
            Self::Copilot => home.join(".github").join("copilot").join("mcp.json"),
        }
    }

    /// The env var that replaces the default path.
    #[must_use]
    pub const fn env_override(self) -> &'static str {
        match self {
            Self::Claude => "CLAUDE_CONFIG_PATH",
            Self::Gemini => "GEMINI_CONFIG_PATH",
            Self::Copilot => "COPILOT_CONFIG_PATH",
        }
    }

    /// The override if set and non-empty, else [`Target::default_path`] under `HOME`.
    ///
    /// # Errors
    ///
    /// [`Error::NoHome`] when neither is set.
    pub fn resolve_path(self, lookup: &impl Lookup) -> Result<PathBuf> {
        let set = |key: &str| lookup.get(key).filter(|v| !v.is_empty());
        if let Some(path) = set(self.env_override()) {
            return Ok(PathBuf::from(path));
        }
        set("HOME")
            .map(|home| self.default_path(Path::new(&home)))
            .ok_or(Error::NoHome)
    }
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for Target {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|t| t.name() == s)
            .ok_or_else(|| Error::UnknownTarget(s.to_owned()))
    }
}

/// What an install or uninstall did to the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Changed {
    /// The entry was new.
    Added,
    /// The entry existed with different contents and was replaced.
    Updated,
    /// Nothing to do; the file was not written.
    Unchanged,
    /// The entry was removed.
    Removed,
}

impl fmt::Display for Changed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Added => "added",
            Self::Updated => "updated",
            Self::Unchanged => "unchanged",
            Self::Removed => "removed",
        })
    }
}
