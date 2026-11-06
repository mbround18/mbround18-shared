//! [`Status`]: the verdict on one installed tool, worded per `contracts/toolchain.md`.

use std::fmt;

use time::Date;

use crate::Tool;

/// What `mbr` thinks of an installed version.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Status {
    /// In support. `note` is the parenthesised detail (`LTS, active until 2027-10-27`).
    Supported {
        /// Detail shown as `ok (<note>)`.
        note: String,
    },
    /// An LTS line past active support, still receiving fixes. Not a warning.
    Maintenance {
        /// End of life.
        until: Date,
    },
    /// A line that is not LTS, for a tool whose policy is LTS.
    NotLts {
        /// The tool.
        tool: Tool,
        /// The installed line.
        line: String,
        /// The newest LTS line.
        newest_lts: String,
    },
    /// Too far behind the newest release.
    Behind {
        /// The tool.
        tool: Tool,
        /// The installed line.
        line: String,
        /// How many releases (Rust minors) or majors behind.
        releases: u64,
        /// The newest line.
        latest: String,
    },
    /// The line reached end of life.
    EndOfLife {
        /// The tool.
        tool: Tool,
        /// The installed line.
        line: String,
        /// When it reached end of life.
        since: Date,
    },
    /// Could not decide.
    Unknown {
        /// Why.
        reason: String,
    },
    /// Not installed.
    Missing {
        /// The tool.
        tool: Tool,
    },
}

impl Status {
    /// Whether `--strict` should fail on this status. `Unknown` and a missing optional tool are
    /// not warnings.
    #[must_use]
    pub const fn is_warning(&self) -> bool {
        match self {
            Self::NotLts { .. } | Self::Behind { .. } | Self::EndOfLife { .. } => true,
            Self::Missing { tool } => !tool.optional(),
            _ => false,
        }
    }

    /// Short machine name: `supported`, `maintenance`, `not-lts`, `behind`, `end-of-life`,
    /// `unknown`, `missing`.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Supported { .. } => "supported",
            Self::Maintenance { .. } => "maintenance",
            Self::NotLts { .. } => "not-lts",
            Self::Behind { .. } => "behind",
            Self::EndOfLife { .. } => "end-of-life",
            Self::Unknown { .. } => "unknown",
            Self::Missing { .. } => "missing",
        }
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Supported { note } => write!(f, "ok ({note})"),
            Self::Maintenance { until } => write!(f, "ok (LTS maintenance until {until})"),
            Self::NotLts {
                tool,
                line,
                newest_lts,
            } => write!(
                f,
                "{} {line} is not an LTS line; newest LTS is {newest_lts}",
                tool.display_name()
            ),
            Self::Behind {
                tool: Tool::Rustc | Tool::Cargo,
                line,
                releases,
                latest,
            } => write!(
                f,
                "rust {line} is {releases} releases behind stable {latest}; Rust supports only the latest stable"
            ),
            Self::Behind {
                tool,
                line,
                releases,
                latest,
            } => write!(
                f,
                "{} {line} is {releases} major release{} behind latest {latest}",
                tool.display_name(),
                if *releases == 1 { "" } else { "s" }
            ),
            Self::EndOfLife { tool, line, since } => {
                write!(
                    f,
                    "{} {line} reached end of life on {since}",
                    tool.display_name()
                )
            }
            Self::Unknown { reason } => write!(f, "unknown ({reason})"),
            Self::Missing { tool } if tool.optional() => write!(
                f,
                "missing (optional, used by {}); install: {}",
                tool.used_by(),
                tool.install_hint()
            ),
            Self::Missing { tool } => {
                write!(f, "missing (required); install: {}", tool.install_hint())
            }
        }
    }
}
