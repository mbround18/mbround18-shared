use realfft::{RealFftPlanner, num_complex::Complex};
use serde::Serialize;

use crate::{Error, Result, Samples, samples::decimate};

/// The rate sounds are compared at. A reference decoded at this rate needs the least memory.
pub const COMPARE_RATE: u32 = 8000;
/// The least sound worth comparing, in seconds.
const LEAST: f32 = 0.25;
/// Quieter than this at either end of a capture is waiting, not sound.
const QUIET: f32 = 0.0005;

/// Whether two sounds are the same recording.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// The same recording.
    Same,
    /// Something in common: perhaps the same recording under another sound, or with an effect on it.
    Unsure,
    /// Not the same recording.
    Different,
}

/// How a capture compares with a reference.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Comparison {
    /// What the score means.
    pub verdict: Verdict,
    /// 0 for nothing in common, 1 for the same but for volume.
    pub score: f32,
    /// Where in the reference the capture's first sound is, in seconds. Only for
    /// [`Verdict::Same`]. In a steady or repeating sound, one of several places that fit.
    pub reference_at: Option<f32>,
    /// When the capture's first sound came, in seconds into the capture.
    pub heard_at: f32,
}

fn trim(mono: &[f32]) -> (usize, &[f32]) {
    let loud = |s: &f32| s.abs() > QUIET;
    let Some(first) = mono.iter().position(loud) else {
        return (0, &[]);
    };
    let last = mono.iter().rposition(loud).unwrap_or(first);
    (first, &mono[first..=last])
}

fn factor(samples: &Samples) -> Result<usize> {
    let rate = samples.rate();
    if rate < COMPARE_RATE || !rate.is_multiple_of(COMPARE_RATE) {
        return Err(Error::Backend(format!(
            "sounds are compared at multiples of {COMPARE_RATE} samples a second, not {rate}"
        )));
    }
    Ok((rate / COMPARE_RATE) as usize)
}

fn energy(samples: &[f32]) -> f64 {
    samples.iter().map(|s| f64::from(*s).powi(2)).sum()
}

fn similarity(needle: &[f32], window: &[f32]) -> f64 {
    let dot: f64 = needle
        .iter()
        .zip(window)
        .map(|(a, b)| f64::from(*a) * f64::from(*b))
        .sum();
    // Upside down sounds the same.
    dot.abs() / (energy(needle) * energy(window)).sqrt().max(1e-12)
}

/// The place in `hay` most like `needle`, and how alike they are.
fn best_match(needle: &[f32], hay: &[f32]) -> (usize, f64) {
    let len = needle.len();
    let size = (4 * len).next_power_of_two();
    let hop = size - len + 1;
    let mut planner = RealFftPlanner::<f32>::new();
    let forward = planner.plan_fft_forward(size);
    let back = planner.plan_fft_inverse(size);
    let mut buffer = vec![0.0f32; size];
    buffer[..len].copy_from_slice(needle);
    let mut key = vec![Complex::default(); size / 2 + 1];
    let mut spectrum = key.clone();
    let needle_energy = energy(needle);
    // A window far quieter than the loudest one would match on rounding noise alone.
    let floor = energy(hay) / hay.len() as f64 * len as f64 * 1e-4;

    let mut best = (0, 0.0);
    // Only fails on wrong buffer sizes, and these come from the plan's own size.
    if forward.process(&mut buffer, &mut key).is_err() {
        return best;
    }
    let mut from = 0;
    while from + len <= hay.len() {
        let part = &hay[from..(from + size).min(hay.len())];
        buffer.fill(0.0);
        buffer[..part.len()].copy_from_slice(part);
        if forward.process(&mut buffer, &mut spectrum).is_err() {
            return best;
        }
        for (s, k) in spectrum.iter_mut().zip(&key) {
            *s *= k.conj();
        }
        // The first and last bins of a real signal have no imaginary part.
        for end in [0, size / 2] {
            spectrum[end].im = 0.0;
        }
        if back.process(&mut spectrum, &mut buffer).is_err() {
            return best;
        }
        let mut window = energy(&part[..len]);
        for at in 0..hop.min(part.len() - len + 1) {
            if at > 0 {
                window += f64::from(part[at - 1]).mul_add(
                    -f64::from(part[at - 1]),
                    f64::from(part[at + len - 1]).powi(2),
                );
            }
            let dot = f64::from(buffer[at].abs()) / size as f64;
            let score = dot / (needle_energy * window.max(floor)).sqrt().max(1e-12);
            if score > best.1 {
                best = (from + at, score);
            }
        }
        from += hop;
    }
    best
}

/// Whether `capture` is a stretch of `reference`, and which.
///
/// Volume doesn't matter, and silence around the capture is ignored. The capture may start
/// anywhere and run past the end into the start again, as a loop does. Both must be the same
/// recording at the same speed: another performance of a tune is a different sound.
///
/// Takes a moment of computing: about a second for half a minute against half an hour.
///
/// # Errors
///
/// [`Error::TooShort`] when either has less than a quarter of a second of sound, and
/// [`Error::Backend`] for a rate that isn't a multiple of [`COMPARE_RATE`].
pub fn compare(capture: &Samples, reference: &Samples) -> Result<Comparison> {
    let steps = factor(capture)?;
    let reference_steps = factor(reference)?;
    let (first, heard) = trim(capture.mono());
    let least = |rate: u32| (LEAST * rate as f32) as usize;
    if heard.len() < least(capture.rate()) {
        return Err(Error::TooShort("the capture is silent or nearly so"));
    }
    if trim(reference.mono()).1.len() < least(reference.rate()) {
        return Err(Error::TooShort("the reference is silent or nearly so"));
    }

    let once = decimate(reference.mono(), reference_steps, 0);
    let needle = decimate(heard, steps, 0);
    // Go round again, so a capture that runs past the end still fits.
    let hay: Vec<f32> = once
        .iter()
        .copied()
        .cycle()
        .take(once.len() + needle.len())
        .collect();
    let (mut at, mut score) = best_match(&needle, &hay);

    // The capture's samples rarely fall exactly on the reference's. Try the steps between.
    let mut phase = 0;
    for p in 1..steps {
        let shifted = decimate(heard, steps, p);
        for place in at.saturating_sub(1)..=at + 1 {
            if let Some(window) = hay.get(place..place + shifted.len()) {
                let s = similarity(&shifted, window);
                if s > score {
                    (at, phase, score) = (place, p, s);
                }
            }
        }
    }

    let verdict = match score {
        s if s >= 0.5 => Verdict::Same,
        s if s >= 0.3 => Verdict::Unsure,
        _ => Verdict::Different,
    };
    let start = at as f32 / COMPARE_RATE as f32 - phase as f32 / capture.rate() as f32;
    let length = once.len() as f32 / COMPARE_RATE as f32;
    let hundredths = |s: f32| (s * 100.0).round() / 100.0;
    Ok(Comparison {
        verdict,
        score: hundredths(score.min(1.0) as f32),
        reference_at: (verdict == Verdict::Same)
            .then(|| hundredths(start.rem_euclid(length)) % hundredths(length)),
        heard_at: hundredths(first as f32 / capture.rate() as f32),
    })
}
