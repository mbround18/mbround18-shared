//! The Z-Image-Turbo denoising schedule and refine strengths.
//!
//! Z-Image-Turbo's scheduler shifts its training sigmas by 3 and does not shift dynamically, so
//! an `n`-step schedule is a straight line from the largest sigma (1.0) to the smallest
//! (`3 · 0.001 / (1 + 2 · 0.001)`), followed by 0. The model is given `1 − sigma` as its time.

/// The smallest shifted training sigma: `shift · s / (1 + (shift − 1) · s)` at `s = 1/1000`.
const SIGMA_MIN: f64 = 0.003 / 1.002;

/// `steps + 1` sigmas, from 1.0 down to 0.0.
pub(crate) fn sigmas(steps: u32) -> Vec<f64> {
    let n = f64::from(steps.max(1));
    let mut out: Vec<f64> = (0..steps.max(1))
        .map(|i| (f64::from(i) / n).mul_add(SIGMA_MIN - 1.0, 1.0))
        .collect();
    out.push(0.0);
    out
}

/// The model's time input for a sigma.
pub(crate) fn model_time(sigma: f64) -> f64 {
    1.0 - sigma
}

/// How much an upscale stage may change the picture.
///
/// Measured on a 9-step schedule: `Light` mostly smooths, `Medium` adds texture cleanly, and
/// `Strong` can start to distort; entering earlier (sigma around 0.67) grew a duplicate subject
/// in tiles that only see part of the scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum RefineStrength {
    /// Enter at step 6 of 9 (sigma ≈ 0.335).
    Light,
    /// Enter at step 5 of 9 (sigma ≈ 0.446). The default.
    #[default]
    Medium,
    /// Enter at step 4 of 9 (sigma ≈ 0.557).
    Strong,
    /// Enter at this step of the schedule; must be at least 1 and below the step count.
    EntryStep(u32),
}

impl RefineStrength {
    /// The step of a `steps`-long schedule the refine starts at, or `None` when out of range.
    #[cfg_attr(not(feature = "upscale"), allow(dead_code))]
    pub(crate) fn entry_step(self, steps: u32) -> Option<u32> {
        // Named strengths are defined on 9 steps; scale them to other lengths.
        let scaled = |of_nine: u32| {
            (of_nine * steps)
                .div_ceil(9)
                .clamp(1, steps.saturating_sub(1))
        };
        let step = match self {
            Self::Light => scaled(6),
            Self::Medium => scaled(5),
            Self::Strong => scaled(4),
            Self::EntryStep(n) => n,
        };
        (step >= 1 && step < steps).then_some(step)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nine_step_sigmas_match_the_spike() {
        let s = sigmas(9);
        assert_eq!(s.len(), 10);
        assert!((s[0] - 1.0).abs() < 1e-12);
        assert_eq!(s[9], 0.0);
        for (entry, want) in [(6, 0.335), (5, 0.446), (4, 0.557), (3, 0.668)] {
            assert!(
                (s[entry] - want).abs() < 0.002,
                "entry {entry}: {} vs {want}",
                s[entry]
            );
        }
        assert!(s.windows(2).all(|w| w[0] > w[1]));
    }

    #[test]
    fn named_strengths_map_to_spike_entry_steps() {
        assert_eq!(RefineStrength::Light.entry_step(9), Some(6));
        assert_eq!(RefineStrength::Medium.entry_step(9), Some(5));
        assert_eq!(RefineStrength::Strong.entry_step(9), Some(4));
        assert_eq!(RefineStrength::default(), RefineStrength::Medium);
    }

    #[test]
    fn explicit_entry_steps_are_bounded() {
        assert_eq!(RefineStrength::EntryStep(0).entry_step(9), None);
        assert_eq!(RefineStrength::EntryStep(9).entry_step(9), None);
        assert_eq!(RefineStrength::EntryStep(8).entry_step(9), Some(8));
    }

    #[test]
    fn model_time_is_one_minus_sigma() {
        assert!((model_time(0.25) - 0.75).abs() < 1e-12);
    }
}
