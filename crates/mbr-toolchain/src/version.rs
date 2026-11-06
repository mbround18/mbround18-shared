//! [`Version`]: a tolerant `major[.minor[.patch]]` read from whatever a tool prints.

use std::{cmp::Ordering, fmt, str::FromStr};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A version as tools print it: `26.13.0`, `1.99`, `18.1`. Missing parts sort before present
/// ones, so `1.99 < 1.99.0 < 1.99.1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Version {
    /// Major part.
    pub major: u64,
    /// Minor part, when printed.
    pub minor: Option<u64>,
    /// Patch part, when printed.
    pub patch: Option<u64>,
}

/// How a tool names its release lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineShape {
    /// `26`, `12` (Node, pnpm, Postgres, Docker). A `0.x` version is named `0.x`.
    Major,
    /// `1.99`, `1.37` (Rust, Kubernetes).
    MajorMinor,
}

impl Version {
    /// A full `major.minor.patch`.
    #[must_use]
    pub const fn new(major: u64, minor: u64, patch: u64) -> Self {
        Self {
            major,
            minor: Some(minor),
            patch: Some(patch),
        }
    }

    /// The first `v?N[.N[.N]]` token in `text` that does not sit inside a word, e.g. `1.99.1`
    /// from `rustc 1.99.1 (58cf8f9c3 2026-10-13)` or `1.37.2` from `Client Version: v1.37.2`.
    #[must_use]
    pub fn parse_loose(text: &str) -> Option<Self> {
        let bytes = text.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i].is_ascii_digit() && Self::token_start(bytes, i) {
                let end = bytes[i..]
                    .iter()
                    .position(|b| !(b.is_ascii_digit() || *b == b'.'))
                    .map_or(bytes.len(), |p| i + p);
                if let Some(v) = Self::parse_strict(text[i..end].trim_end_matches('.')) {
                    return Some(v);
                }
                i = end;
            } else {
                i += 1;
            }
        }
        None
    }

    fn token_start(bytes: &[u8], i: usize) -> bool {
        match i.checked_sub(1).map(|p| bytes[p]) {
            None => true,
            Some(b'v' | b'V') => i < 2 || !bytes[i - 2].is_ascii_alphanumeric(),
            Some(b) => !(b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-'),
        }
    }

    fn parse_strict(s: &str) -> Option<Self> {
        let s = s.strip_prefix('v').unwrap_or(s);
        let mut parts = s.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next().map(str::parse).transpose().ok()?;
        let patch = parts.next().map(str::parse).transpose().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self {
            major,
            minor,
            patch,
        })
    }

    /// The release line this version belongs to: `"26"` (`Major`) or `"1.99"` (`MajorMinor`).
    #[must_use]
    pub fn line(&self, shape: LineShape) -> String {
        match (shape, self.minor) {
            (LineShape::MajorMinor, Some(minor)) => format!("{}.{minor}", self.major),
            (LineShape::Major, Some(minor)) if self.major == 0 => format!("0.{minor}"),
            _ => self.major.to_string(),
        }
    }

    /// Whether this version falls in `line` (a line name parsed as a version): same major, and
    /// the same minor when the line names one.
    #[must_use]
    pub fn in_line(&self, line: &Self) -> bool {
        self.major == line.major && (line.minor.is_none() || line.minor == self.minor)
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch).cmp(&(other.major, other.minor, other.patch))
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.major)?;
        if let Some(minor) = self.minor {
            write!(f, ".{minor}")?;
            if let Some(patch) = self.patch {
                write!(f, ".{patch}")?;
            }
        }
        Ok(())
    }
}

impl FromStr for Version {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse_strict(s.trim()).ok_or_else(|| format!("not a version: {s:?}"))
    }
}

impl Serialize for Version {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Version {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}
