//! Attempt-indexed delay table shared by consumer naks and the outbox relay.

use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use crate::{EventsError, Result};

/// The default table: `1s, 5s, 30s, 2m, 10m`.
pub const DEFAULT_BACKOFF: [Duration; 5] = [
    Duration::from_secs(1),
    Duration::from_secs(5),
    Duration::from_secs(30),
    Duration::from_secs(120),
    Duration::from_secs(600),
];

/// A non-empty table of delays indexed by 1-based attempt; attempts past the end use the last entry.
///
/// Parses from `1s,5s,30s` (humantime, comma-separated) for environment overlays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backoff(Vec<Duration>);

impl Default for Backoff {
    fn default() -> Self {
        Self(DEFAULT_BACKOFF.to_vec())
    }
}

impl Backoff {
    /// A table from explicit delays.
    ///
    /// # Errors
    /// [`EventsError::Config`] when `table` is empty.
    pub fn new(table: impl Into<Vec<Duration>>) -> Result<Self> {
        let table = table.into();
        if table.is_empty() {
            return Err(EventsError::config("backoff table must not be empty"));
        }
        Ok(Self(table))
    }

    /// Delay before the retry following `attempt` (1-based; `0` is treated as `1`).
    #[must_use]
    pub fn delay(&self, attempt: u32) -> Duration {
        let idx = usize::try_from(attempt.max(1)).unwrap_or(usize::MAX) - 1;
        self.0[idx.min(self.0.len() - 1)]
    }

    /// The table.
    #[must_use]
    pub fn as_slice(&self) -> &[Duration] {
        &self.0
    }

    /// Number of entries.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.0.len()
    }

    /// Always `false`: a `Backoff` cannot be empty.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        false
    }
}

impl FromStr for Backoff {
    type Err = EventsError;

    fn from_str(s: &str) -> Result<Self> {
        let table = s
            .split(',')
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(|t| {
                humantime::parse_duration(t)
                    .map_err(|e| EventsError::config(format!("backoff entry {t:?}: {e}")))
            })
            .collect::<Result<Vec<_>>>()?;
        Self::new(table)
    }
}

impl fmt::Display for Backoff {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, d) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str(",")?;
            }
            write!(f, "{}", humantime::format_duration(*d))?;
        }
        Ok(())
    }
}

impl serde::Serialize for Backoff {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> serde::Deserialize<'de> for Backoff {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_table_and_clamping() {
        let b = Backoff::default();
        assert_eq!(b.delay(0), Duration::from_secs(1));
        assert_eq!(b.delay(1), Duration::from_secs(1));
        assert_eq!(b.delay(2), Duration::from_secs(5));
        assert_eq!(b.delay(5), Duration::from_secs(600));
        assert_eq!(b.delay(50), Duration::from_secs(600));
        assert_eq!(b.delay(u32::MAX), Duration::from_secs(600));
        assert_eq!(b.len(), 5);
    }

    #[test]
    fn parse_and_display() {
        let b: Backoff = "1s, 5s,30m".parse().unwrap();
        assert_eq!(
            b.as_slice(),
            &[
                Duration::from_secs(1),
                Duration::from_secs(5),
                Duration::from_mins(30)
            ]
        );
        assert_eq!(b.to_string(), "1s,5s,30m");
        assert_eq!(Backoff::default().to_string(), "1s,5s,30s,2m,10m");
        let round: Backoff = Backoff::default().to_string().parse().unwrap();
        assert_eq!(round, Backoff::default());
    }

    #[test]
    fn empty_and_garbage_are_config_errors() {
        assert!(matches!(
            Backoff::new(Vec::new()),
            Err(EventsError::Config(_))
        ));
        assert!(matches!("".parse::<Backoff>(), Err(EventsError::Config(_))));
        assert!(matches!(
            ",,".parse::<Backoff>(),
            Err(EventsError::Config(_))
        ));
        assert!(matches!(
            "1s,soon".parse::<Backoff>(),
            Err(EventsError::Config(m)) if m.contains("soon")
        ));
    }

    #[test]
    fn serde_as_string() {
        let json = serde_json::to_string(&Backoff::default()).unwrap();
        assert_eq!(json, "\"1s,5s,30s,2m,10m\"");
        let b: Backoff = serde_json::from_str("\"2s,4s\"").unwrap();
        assert_eq!(b.len(), 2);
    }
}
