/// Per-chunk timeout from measured throughput, with a floor below which the link is "starved".
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimeoutRule {
    /// Throughput floor in bytes per second (3500).
    pub floor_bps: f64,
    /// Multiplier over the expected transfer time (4).
    pub slack: f64,
    /// Shortest timeout (30 s).
    pub min_ms: u64,
    /// Longest timeout, also used when no rate is known (300 s).
    pub max_ms: u64,
}

impl Default for TimeoutRule {
    fn default() -> Self {
        Self {
            floor_bps: 3_500.0,
            slack: 4.0,
            min_ms: 30_000,
            max_ms: 300_000,
        }
    }
}

impl TimeoutRule {
    /// `max_ms` without a rate, else `clamp(bytes / max(rate, floor) · slack · 1000, min, max)`.
    #[must_use]
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    pub fn timeout_ms(&self, bytes: u64, rate: Option<f64>) -> u64 {
        let Some(rate) = rate else { return self.max_ms };
        let rate = if rate.is_nan() {
            self.floor_bps
        } else {
            rate.max(self.floor_bps)
        };
        let ms = bytes as f64 / rate * self.slack * 1000.0;
        (ms as u64).clamp(self.min_ms, self.max_ms)
    }

    /// The measured rate is below the floor. Unknown rates are not starved.
    #[must_use]
    pub fn starved(&self, rate: Option<f64>) -> bool {
        rate.is_some_and(|r| r < self.floor_bps)
    }
}
