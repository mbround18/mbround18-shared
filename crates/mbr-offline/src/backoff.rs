/// Exponential backoff with jitter: `min(cap, base·2^min(failures, max_exponent)) · (0.5 + jitter)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Backoff {
    /// Delay after the first failure before jitter (500 ms).
    pub base_ms: u64,
    /// Upper bound before jitter (15 s).
    pub cap_ms: u64,
    /// Doubling stops after this many failures (5).
    pub max_exponent: u32,
}

impl Default for Backoff {
    fn default() -> Self {
        Self {
            base_ms: 500,
            cap_ms: 15_000,
            max_exponent: 5,
        }
    }
}

impl Backoff {
    /// The delay after `failures` failures. `jitter` is clamped into `[0, 1)`; NaN counts as 0.
    #[must_use]
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    pub fn delay_ms(&self, failures: u32, jitter: f64) -> u64 {
        let jitter = if jitter.is_nan() {
            0.0
        } else {
            jitter.clamp(0.0, 0.999_999)
        };
        let exp = failures.min(self.max_exponent).min(63);
        let raw = self.base_ms.saturating_mul(1u64 << exp).min(self.cap_ms);
        // Values are at most cap · 1.5, far inside f64's exact integer range.
        (raw as f64 * (0.5 + jitter)).floor() as u64
    }
}
