//! Session lifetimes and limits.

use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Lifetimes and limits; see `SessionManager` for how each is applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionPolicy {
    /// Hard lifetime from issue. Default 8 h.
    pub absolute: Duration,
    /// Lifetime without a request. Default 30 min.
    pub idle: Duration,
    /// Oldest sessions beyond this are evicted on issue. Default 10.
    pub max_sessions_per_user: u32,
    /// How often `sweeper` runs. Default 5 min.
    pub sweep_interval: Duration,
    /// `last_seen` is only written when older than this. Default 60 s.
    pub touch_granularity: Duration,
    /// Absolute and idle lifetime of `CredentialManagement` sessions. Default 15 min.
    pub recovery_scope_lifetime: Duration,
}

impl Default for SessionPolicy {
    fn default() -> Self {
        Self {
            absolute: Duration::from_hours(8),
            idle: Duration::from_mins(30),
            max_sessions_per_user: 10,
            sweep_interval: Duration::from_mins(5),
            touch_granularity: Duration::from_secs(60),
            recovery_scope_lifetime: Duration::from_mins(15),
        }
    }
}

impl SessionPolicy {
    /// Set `absolute`.
    #[must_use]
    pub const fn absolute(mut self, d: Duration) -> Self {
        self.absolute = d;
        self
    }
    /// Set `idle`.
    #[must_use]
    pub const fn idle(mut self, d: Duration) -> Self {
        self.idle = d;
        self
    }
    /// Set `max_sessions_per_user` (0 = unlimited).
    #[must_use]
    pub const fn max_sessions_per_user(mut self, n: u32) -> Self {
        self.max_sessions_per_user = n;
        self
    }
    /// Set `sweep_interval`.
    #[must_use]
    pub const fn sweep_interval(mut self, d: Duration) -> Self {
        self.sweep_interval = d;
        self
    }
    /// Set `touch_granularity`.
    #[must_use]
    pub const fn touch_granularity(mut self, d: Duration) -> Self {
        self.touch_granularity = d;
        self
    }
    /// Set `recovery_scope_lifetime`.
    #[must_use]
    pub const fn recovery_scope_lifetime(mut self, d: Duration) -> Self {
        self.recovery_scope_lifetime = d;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults() {
        let p = SessionPolicy::default();
        assert_eq!(p.absolute, Duration::from_hours(8));
        assert_eq!(p.idle, Duration::from_mins(30));
        assert_eq!(p.max_sessions_per_user, 10);
        assert_eq!(p.sweep_interval, Duration::from_mins(5));
        assert_eq!(p.touch_granularity, Duration::from_secs(60));
        assert_eq!(p.recovery_scope_lifetime, Duration::from_mins(15));
    }
}
