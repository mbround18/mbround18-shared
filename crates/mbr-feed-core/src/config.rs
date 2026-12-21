//! Feed timing and where to start.

use std::time::Duration;

use crate::ConfigError;

/// Where a feed starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Start {
    /// After the newest committed row, waiting for the source to answer rather than guessing.
    #[default]
    AfterNewest,
    /// After this id (a consumer that keeps its own cursor). `After(0)` reads everything.
    After(i64),
}

/// A feed's settings. Built through [`Feed::builder`](crate::Feed::builder).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedConfig {
    /// `[a-z0-9_.-]{1,64}`; labels metrics and spans.
    pub name: String,
    /// The longest wait between polls without a wake. Default 100 ms.
    pub poll_interval: Duration,
    /// How long one read may take before it is abandoned. Default 15 s.
    pub poll_timeout: Duration,
    /// The shortest time between the starts of two polls, so wake storms coalesce. Default 10 ms.
    pub wake_gap: Duration,
    /// How long after its insert a row is trusted to have every lower id settled. Must exceed
    /// the longest inserting transaction. Default 2 s.
    pub commit_grace: Duration,
    /// Where to start. Default [`Start::AfterNewest`].
    pub start: Start,
}

impl FeedConfig {
    /// Defaults with this name.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            poll_interval: Duration::from_millis(100),
            poll_timeout: Duration::from_secs(15),
            wake_gap: Duration::from_millis(10),
            commit_grace: Duration::from_secs(2),
            start: Start::AfterNewest,
        }
    }

    /// Check every rule.
    ///
    /// # Errors
    /// The first value out of range.
    pub fn validate(&self) -> Result<(), ConfigError> {
        let name_ok = !self.name.is_empty()
            && self.name.len() <= 64
            && self
                .name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b));
        if !name_ok {
            return Err(ConfigError::Name);
        }
        if self.poll_interval.is_zero() {
            return Err(ConfigError::PollInterval);
        }
        if self.poll_timeout < self.poll_interval {
            return Err(ConfigError::PollTimeout);
        }
        if self.wake_gap > self.poll_interval {
            return Err(ConfigError::WakeGap);
        }
        if self.commit_grace.is_zero() {
            return Err(ConfigError::CommitGrace);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid() {
        assert_eq!(FeedConfig::new("world_events").validate(), Ok(()));
    }

    #[test]
    fn each_rule_is_checked() {
        for bad in ["", "World", "a b", &"x".repeat(65)] {
            assert_eq!(
                FeedConfig::new(bad).validate(),
                Err(ConfigError::Name),
                "{bad:?}"
            );
        }
        assert_eq!(FeedConfig::new("a.b-c_1").validate(), Ok(()));

        let mut c = FeedConfig::new("f");
        c.poll_interval = Duration::ZERO;
        c.wake_gap = Duration::ZERO;
        assert_eq!(c.validate(), Err(ConfigError::PollInterval));

        let mut c = FeedConfig::new("f");
        c.poll_timeout = Duration::from_millis(50);
        assert_eq!(c.validate(), Err(ConfigError::PollTimeout));

        let mut c = FeedConfig::new("f");
        c.wake_gap = Duration::from_millis(200);
        assert_eq!(c.validate(), Err(ConfigError::WakeGap));

        let mut c = FeedConfig::new("f");
        c.commit_grace = Duration::ZERO;
        assert_eq!(c.validate(), Err(ConfigError::CommitGrace));
    }
}
