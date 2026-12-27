use std::{f64::consts::PI, time::Duration};

/// Mono sound in memory: `rate` samples a second, full scale at ±1.
#[derive(Clone, PartialEq, Default)]
pub struct Samples {
    rate: u32,
    mono: Vec<f32>,
}

impl std::fmt::Debug for Samples {
    /// The size only: recordings don't belong in logs.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Samples")
            .field("rate", &self.rate)
            .field("length", &self.length())
            .finish_non_exhaustive()
    }
}

impl Samples {
    /// Sound from samples. A sample that isn't a number becomes 0.
    #[must_use]
    pub fn new(rate: u32, mut mono: Vec<f32>) -> Self {
        for s in &mut mono {
            if !s.is_finite() {
                *s = 0.0;
            }
        }
        Self { rate, mono }
    }

    /// Sound from raw little-endian 32-bit floats. A partial sample at the end is dropped.
    #[must_use]
    pub fn from_f32le(rate: u32, bytes: &[u8]) -> Self {
        let (samples, _) = bytes.as_chunks::<4>();
        Self::new(
            rate,
            samples.iter().map(|b| f32::from_le_bytes(*b)).collect(),
        )
    }

    /// Samples a second.
    #[must_use]
    pub const fn rate(&self) -> u32 {
        self.rate
    }

    /// The samples.
    #[must_use]
    pub fn mono(&self) -> &[f32] {
        &self.mono
    }

    /// Whether there is nothing at all, not even silence.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.mono.is_empty() || self.rate == 0
    }

    /// How long it lasts.
    #[must_use]
    pub fn length(&self) -> Duration {
        if self.rate == 0 {
            return Duration::ZERO;
        }
        Duration::from_secs_f64(self.mono.len() as f64 / f64::from(self.rate))
    }

    /// Its first `length`.
    #[must_use]
    pub fn start(&self, length: Duration) -> Self {
        let n = (length.as_secs_f64() * f64::from(self.rate)) as usize;
        Self {
            rate: self.rate,
            mono: self.mono[..n.min(self.mono.len())].to_vec(),
        }
    }
}

/// Every `factor`th sample from `phase`, after removing what the lower rate can't hold.
pub(crate) fn decimate(input: &[f32], factor: usize, phase: usize) -> Vec<f32> {
    if factor <= 1 {
        return input.to_vec();
    }
    let half = 16 * factor;
    let cutoff = 0.92 / factor as f64;
    // A windowed sinc, summing to 1.
    let mut taps: Vec<f64> = (0..=2 * half)
        .map(|i| {
            let x = i as f64 - half as f64;
            let sinc = if x == 0.0 {
                1.0
            } else {
                (PI * cutoff * x).sin() / (PI * cutoff * x)
            };
            let window = (PI * x / (half as f64 + 1.0)).cos().mul_add(0.5, 0.5);
            sinc * window
        })
        .collect();
    let sum: f64 = taps.iter().sum();
    for t in &mut taps {
        *t /= sum;
    }
    (phase..input.len())
        .step_by(factor)
        .map(|centre| {
            let from = centre.saturating_sub(half);
            let to = (centre + half + 1).min(input.len());
            let first_tap = from + half - centre;
            let sum: f64 = input[from..to]
                .iter()
                .zip(&taps[first_tap..])
                .map(|(s, t)| f64::from(*s) * t)
                .sum();
            sum as f32
        })
        .collect()
}
