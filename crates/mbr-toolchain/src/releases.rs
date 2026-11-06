//! Normalised release data: one [`Releases`] per tool, the shape of the embedded snapshot and
//! the cache files.

use std::{fmt, time::Duration};

use serde::{Deserialize, Serialize};
use time::Date;

use crate::Version;

time::serde::format_description!(ymd, Date, "[year]-[month]-[day]");

mod opt_ymd {
    use serde::{Deserialize, Deserializer, Serializer};
    use time::Date;

    #[allow(clippy::ref_option)] // serde's `serialize_with` passes `&Option<T>`.
    #[allow(clippy::trivially_copy_pass_by_ref, reason = "serde `with` signature")]
    pub(super) fn serialize<S: Serializer>(v: &Option<Date>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            Some(d) => super::ymd::serialize(d, s),
            None => s.serialize_none(),
        }
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Date>, D::Error> {
        #[derive(Deserialize)]
        struct Wrap(#[serde(with = "super::ymd")] Date);
        Ok(Option::<Wrap>::deserialize(d)?.map(|w| w.0))
    }
}

/// One release line (`"26"`, `"1.99"`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    /// The line name as the project uses it.
    pub name: String,
    /// The project calls this line LTS.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lts: bool,
    /// When the line became LTS.
    #[serde(default, with = "opt_ymd", skip_serializing_if = "Option::is_none")]
    pub lts_from: Option<Date>,
    /// End of active support (after it, an LTS line is in maintenance).
    #[serde(default, with = "opt_ymd", skip_serializing_if = "Option::is_none")]
    pub active_until: Option<Date>,
    /// End of life: no fixes at all from this date.
    #[serde(default, with = "opt_ymd", skip_serializing_if = "Option::is_none")]
    pub eol: Option<Date>,
    /// The newest release in the line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest: Option<Version>,
}

impl Line {
    /// The line name parsed as a version (`26` → 26, `1.99` → 1.99).
    #[must_use]
    pub fn version(&self) -> Option<Version> {
        self.name.parse().ok()
    }

    /// LTS on `today`: marked LTS and, when `lts_from` is known, already past it.
    #[must_use]
    pub fn is_lts(&self, today: Date) -> bool {
        self.lts && self.lts_from.is_none_or(|from| from <= today)
    }

    /// End of life on or before `today`.
    #[must_use]
    pub fn is_eol(&self, today: Date) -> bool {
        self.eol.is_some_and(|eol| eol <= today)
    }
}

/// Where a [`Releases`] value came from (reported with every answer, FR-011).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FeedSource {
    /// Fetched just now.
    #[default]
    Network,
    /// The local cache, this old.
    Cache {
        /// Age of the cache entry.
        age: Duration,
    },
    /// The snapshot compiled into this binary, fetched on `date`.
    Embedded {
        /// When the snapshot was taken.
        date: Date,
    },
}

impl fmt::Display for FeedSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Network => f.write_str("network"),
            Self::Cache { age } => {
                let hours = age.as_secs() / 3600;
                if hours == 0 {
                    write!(f, "cache, {}m old", age.as_secs() / 60)
                } else {
                    write!(f, "cache, {hours}h old")
                }
            }
            Self::Embedded { date } => write!(f, "embedded snapshot {date}"),
        }
    }
}

/// All known lines of one tool, newest first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Releases {
    /// Feed stem (`nodejs`, `rust`, `sops`).
    pub tool: String,
    /// When the data was fetched.
    #[serde(with = "ymd")]
    pub fetched: Date,
    /// Release lines, newest first.
    pub lines: Vec<Line>,
    /// Where this value came from; not stored.
    #[serde(skip)]
    pub source: FeedSource,
}

impl Releases {
    /// The line `version` belongs to.
    #[must_use]
    pub fn line_of(&self, version: &Version) -> Option<&Line> {
        self.lines
            .iter()
            .find(|l| l.version().is_some_and(|lv| version.in_line(&lv)))
    }

    /// The newest line.
    #[must_use]
    pub fn newest(&self) -> Option<&Line> {
        self.lines.first()
    }

    /// The newest LTS line that is not end of life on `today`.
    #[must_use]
    pub fn newest_lts(&self, today: Date) -> Option<&Line> {
        self.lines
            .iter()
            .find(|l| l.is_lts(today) && !l.is_eol(today))
    }

    /// Pretty JSON with a trailing newline (the on-disk form).
    ///
    /// # Errors
    ///
    /// Serialisation failure (not expected for this type).
    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self).map(|s| s + "\n")
    }
}
