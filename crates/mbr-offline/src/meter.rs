use std::collections::VecDeque;

/// Throughput over a sliding window, in bytes per second.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meter {
    window_ms: i64,
    samples: VecDeque<(i64, u64)>,
}

impl Default for Meter {
    fn default() -> Self {
        Self::new(10_000)
    }
}

impl Meter {
    /// A meter keeping samples for `window_ms`.
    #[must_use]
    pub fn new(window_ms: u64) -> Self {
        Self {
            window_ms: i64::try_from(window_ms).unwrap_or(i64::MAX),
            samples: VecDeque::new(),
        }
    }

    fn evict(&mut self, now_ms: i64) {
        let oldest = now_ms.saturating_sub(self.window_ms);
        while self.samples.front().is_some_and(|&(at, _)| at < oldest) {
            self.samples.pop_front();
        }
    }

    /// Record `bytes` finished at `at_ms`.
    pub fn add(&mut self, at_ms: i64, bytes: u64) {
        self.samples.push_back((at_ms, bytes));
        self.evict(at_ms);
    }

    /// `None` with fewer than two samples in the window, else `total · 1000 / max(1000, now − first)`.
    #[allow(clippy::cast_precision_loss)]
    pub fn rate(&mut self, now_ms: i64) -> Option<f64> {
        self.evict(now_ms);
        if self.samples.len() < 2 {
            return None;
        }
        let first = self.samples.front()?.0;
        let total: u64 = self.samples.iter().map(|&(_, b)| b).sum();
        let span = now_ms.saturating_sub(first).max(1000);
        Some(total as f64 * 1000.0 / span as f64)
    }
}
