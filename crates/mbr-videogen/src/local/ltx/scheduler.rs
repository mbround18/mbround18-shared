// Copyright FerrisMind contributors (candle-video, https://github.com/FerrisMind/candle-video).
// Licensed under the Apache License, Version 2.0 (see NOTICE); modified for mbr-videogen.
// Adapted from candle-video c2d209b
// (src/models/ltx_video/scheduler.rs, a port of diffusers' FlowMatchEulerDiscreteScheduler).

//! Flow-matching Euler steps over the distilled preset's sigmas.
//!
//! Only what the distilled preset uses is kept: given sigmas, no dynamic shift (`mu = 0`
//! makes the exponential time shift the identity), the stretch to `shift_terminal`, the
//! deterministic Euler step, and the per-token step for image conditioning. Karras,
//! exponential and beta sigmas, stochastic sampling and the trait plumbing are dropped.

use candle_core::{DType, Result, Tensor};

use super::config::SamplingConfig;

/// Euler steps over a fixed sigma schedule (the terminal 0 appended).
#[derive(Debug, Clone, PartialEq)]
pub struct Scheduler {
    sigmas: Vec<f32>,
    num_train_timesteps: f32,
}

impl Scheduler {
    /// The schedule for `cfg`: its sigmas stretched so the last equals `shift_terminal`,
    /// then a terminal 0.
    #[must_use]
    pub fn new(cfg: &SamplingConfig) -> Self {
        let mut sigmas = cfg.sigmas.clone();
        if let Some(&last) = sigmas.last() {
            let scale = (1.0 - last) / (1.0 - cfg.shift_terminal);
            if scale > 0.0 {
                for s in &mut sigmas {
                    *s = 1.0 - (1.0 - *s) / scale;
                }
            }
        }
        sigmas.push(0.0);
        #[allow(clippy::cast_precision_loss)] // 1000
        let num_train_timesteps = cfg.num_train_timesteps as f32;
        Self {
            sigmas,
            num_train_timesteps,
        }
    }

    /// Number of steps.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.sigmas.len() - 1
    }

    /// Whether there are no steps.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Sigmas, one per step plus the terminal 0.
    #[must_use]
    pub fn sigmas(&self) -> &[f32] {
        &self.sigmas
    }

    /// The model timestep of each step: sigma × 1000 (1000, 979.4, 959.1, 938.5, 918.2,
    /// 703.4, 100.0 for the distilled preset; the spike truncated them to integers).
    #[must_use]
    pub fn timesteps(&self) -> Vec<f32> {
        self.sigmas[..self.len()]
            .iter()
            .map(|s| s * self.num_train_timesteps)
            .collect()
    }

    /// One Euler step `x + (σ[i+1] − σ[i]) · v` for step `i`, in f32.
    ///
    /// # Errors
    /// `i` out of range, mismatched shapes, or a device error.
    pub fn step(&self, i: usize, velocity: &Tensor, sample: &Tensor) -> Result<Tensor> {
        if i >= self.len() {
            candle_core::bail!("step {i} beyond the schedule");
        }
        let dt = f64::from(self.sigmas[i + 1] - self.sigmas[i]);
        sample.to_dtype(DType::F32)? + (velocity.to_dtype(DType::F32)? * dt)?
    }

    /// Per-token Euler step (diffusers' `per_token_timesteps` path): each token moves from
    /// its own sigma `t/1000` to the largest schedule sigma strictly below it, so a token at
    /// timestep 0 does not move. `timesteps`: `[B, N]`; `velocity`, `sample`: `[B, N, C]`.
    ///
    /// # Errors
    /// Mismatched shapes or a device error.
    pub fn step_per_token(
        &self,
        velocity: &Tensor,
        timesteps: &Tensor,
        sample: &Tensor,
    ) -> Result<Tensor> {
        let device = sample.device();
        let sig = timesteps
            .to_dtype(DType::F32)?
            .affine(1.0 / f64::from(self.num_train_timesteps), 0.0)?;
        let n = self.sigmas.len();
        let table = Tensor::from_vec(self.sigmas.clone(), (n, 1, 1), device)?;
        let below = table
            .broadcast_lt(&(sig.unsqueeze(0)? - 1e-6)?)?
            .to_dtype(DType::F32)?;
        let next = below.broadcast_mul(&table)?.max(0)?;
        let dt = (sig - next)?.unsqueeze(2)?;
        // diffusers: prev = sample − dt · v with dt = current − next.
        sample.to_dtype(DType::F32)? - velocity.to_dtype(DType::F32)?.broadcast_mul(&dt)?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::ltx::config::ltxv_098_2b_distilled;
    use candle_core::Device;

    #[test]
    fn distilled_timesteps_match_the_spike() {
        let s = Scheduler::new(&ltxv_098_2b_distilled().sampling);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // spike truncation
        let t: Vec<i64> = s.timesteps().iter().map(|&t| t as i64).collect();
        assert_eq!(t, [1000, 979, 959, 938, 918, 703, 99]);
        assert_eq!(s.sigmas().last().copied(), Some(0.0));
    }

    #[test]
    fn per_token_step_matches_the_plain_step_and_keeps_clean_tokens() -> Result<()> {
        let s = Scheduler::new(&ltxv_098_2b_distilled().sampling);
        let dev = Device::Cpu;
        let x = Tensor::ones((1, 2, 3), DType::F32, &dev)?;
        let v = Tensor::full(2.0_f32, (1, 2, 3), &dev)?;
        let t0 = s.timesteps()[1];
        let ts = Tensor::new(&[[t0, 0.0]], &dev)?;
        let per = s.step_per_token(&v, &ts, &x)?.to_vec3::<f32>()?;
        let plain = s.step(1, &v, &x)?.to_vec3::<f32>()?;
        assert!((per[0][0][0] - plain[0][0][0]).abs() < 1e-5);
        assert!((per[0][1][0] - 1.0).abs() < 1e-6);
        Ok(())
    }
}
