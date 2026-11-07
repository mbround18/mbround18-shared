use serde::{Deserialize, Serialize};

use crate::OfflineError;

/// Bounds for [`Limiter`]: `min ≤ start ≤ max`, `min ≥ 1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct LimiterConfig {
    /// Starting parallelism (4).
    pub start: u32,
    /// Floor (1).
    pub min: u32,
    /// Ceiling (6).
    pub max: u32,
}

impl Default for LimiterConfig {
    fn default() -> Self {
        Self {
            start: 4,
            min: 1,
            max: 6,
        }
    }
}

/// AIMD parallelism: `limit` successes in a row add one, a failure halves it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limiter {
    cfg: LimiterConfig,
    limit: u32,
    streak: u32,
}

impl Limiter {
    /// A limiter at `cfg.start`.
    ///
    /// # Errors
    /// [`OfflineError::InvalidConfig`] unless `1 ≤ min ≤ start ≤ max`.
    pub fn new(cfg: LimiterConfig) -> Result<Self, OfflineError> {
        if cfg.min < 1 || cfg.min > cfg.start || cfg.start > cfg.max {
            return Err(OfflineError::InvalidConfig(format!(
                "limiter needs 1 <= min <= start <= max, got min {} start {} max {}",
                cfg.min, cfg.start, cfg.max
            )));
        }
        Ok(Self {
            cfg,
            limit: cfg.start,
            streak: 0,
        })
    }

    /// Current parallelism.
    #[must_use]
    pub const fn limit(&self) -> u32 {
        self.limit
    }

    /// One request succeeded (a chunk aborted because its file was held also counts).
    pub fn success(&mut self) {
        self.streak += 1;
        if self.streak >= self.limit {
            self.streak = 0;
            self.limit = (self.limit + 1).min(self.cfg.max);
        }
    }

    /// One request failed.
    pub fn failure(&mut self) {
        self.streak = 0;
        self.limit = (self.limit / 2).max(self.cfg.min);
    }
}
