use ebur128::{Channel, EbuR128, Mode};
use realfft::{RealFftPlanner, num_complex::Complex};
use serde::Serialize;

use crate::Samples;

/// At or below this peak, nothing was playing.
const SILENT_DBFS: f32 = -70.0;
/// Quieter than this has no pitch worth naming.
const PITCH_FLOOR_DBFS: f32 = -60.0;
/// Seconds one pitch reading covers.
const PITCH_STEP: f32 = 0.5;
/// How much louder than the moment before counts as a sudden rise.
const RISE_DB: f32 = 9.0;
/// A rise must also reach this level.
const RISE_FLOOR_DBFS: f32 = -50.0;

/// What a sound is like. Levels are in dBFS: 0 is as loud as it can get, -60 is barely there.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Analysis {
    /// How long it is.
    pub seconds: f32,
    /// Whether there was nothing to hear.
    pub silent: bool,
    /// The loudest sample.
    pub peak_dbfs: f32,
    /// The average level.
    pub rms_dbfs: f32,
    /// Loudness as people hear it (EBU R 128). None when it's too quiet or too short to say,
    /// or the rate is outside 8 to 384 kHz.
    pub loudness_lufs: Option<f32>,
    /// Samples in flat tops at full scale: the sound is distorted.
    pub clipped_samples: usize,
    /// The strongest pitch over time; quiet stretches are left out.
    pub pitches: Vec<Pitch>,
    /// Where the energy is, in percent.
    pub bands: Bands,
    /// When the sound suddenly got louder, in seconds: hits, or a sound starting.
    pub rises: Vec<f32>,
}

/// A stretch with one strongest pitch.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Pitch {
    /// Start, in seconds.
    pub from: f32,
    /// End, in seconds.
    pub to: f32,
    /// The pitch in Hz.
    pub hz: f32,
    /// How much of the energy is in it, in percent: near 100 is a pure tone.
    pub share: f32,
}

/// Energy per band, in percent.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Bands {
    /// Below 250 Hz.
    pub bass: f32,
    /// 250 Hz to 2 kHz.
    pub mid: f32,
    /// 2 to 6 kHz.
    pub treble: f32,
    /// Above 6 kHz.
    pub air: f32,
}

pub(crate) fn dbfs(level: f32) -> f32 {
    // Never infinite: JSON has no way to say so.
    (20.0 * level.max(1e-6).log10()).max(-120.0)
}

fn round(v: f32, places: i32) -> f32 {
    let scale = 10f32.powi(places);
    (v * scale).round() / scale
}

fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f64 = samples.iter().map(|s| f64::from(*s).powi(2)).sum();
    (sum / samples.len() as f64).sqrt() as f32
}

/// Power per frequency bin, one row per moment.
pub(crate) struct Spectra {
    pub(crate) rows: Vec<Vec<f32>>,
    /// Hz between bins.
    pub(crate) step_hz: f32,
    /// Seconds between rows.
    pub(crate) step_s: f32,
}

pub(crate) fn spectra(samples: &Samples) -> Spectra {
    let rate = samples.rate().max(1);
    // Capped so that an absurd rate can't make one row enormous.
    let size = (rate as usize / 12).clamp(16, 1 << 16).next_power_of_two();
    let hop = size / 2;
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(size);
    let window: Vec<f32> = (0..size)
        .map(|i| {
            (2.0 * std::f32::consts::PI * i as f32 / size as f32)
                .cos()
                .mul_add(-0.5, 0.5)
        })
        .collect();
    let mut out = vec![Complex::default(); size / 2 + 1];
    let mono = samples.mono();
    let mut rows = Vec::new();
    let mut from = 0;
    while from < mono.len() {
        let part = &mono[from..(from + size).min(mono.len())];
        // A short last part is padded with silence; one shorter than half was in the row before.
        if from == 0 || part.len() > hop {
            let mut frame: Vec<f32> = part.iter().zip(&window).map(|(s, w)| s * w).collect();
            frame.resize(size, 0.0);
            // Only fails on wrong buffer sizes, and these come from the plan's own size.
            if fft.process(&mut frame, &mut out).is_ok() {
                rows.push(out.iter().map(Complex::norm_sqr).collect());
            }
        }
        from += hop;
    }
    Spectra {
        rows,
        step_hz: rate as f32 / size as f32,
        step_s: hop as f32 / rate as f32,
    }
}

fn add(rows: &[Vec<f32>]) -> Vec<f32> {
    let mut sum = vec![0.0; rows.first().map_or(0, Vec::len)];
    for row in rows {
        for (total, v) in sum.iter_mut().zip(row) {
            *total += v;
        }
    }
    sum
}

/// The strongest frequency above 20 Hz, and its share of the energy.
fn strongest(power: &[f32], step_hz: f32) -> Option<(f32, f32)> {
    let lowest = ((20.0 / step_hz).ceil() as usize).max(1);
    let (bin, peak) = power
        .iter()
        .enumerate()
        .skip(lowest)
        .max_by(|a, b| a.1.total_cmp(b.1))?;
    let total: f32 = power.iter().skip(lowest).sum();
    if *peak <= 0.0 || total <= 0.0 {
        return None;
    }
    // Between bins: the top of a parabola through the three highest points, on a log scale.
    let at = |i: usize| power.get(i).copied().unwrap_or(0.0).max(1e-20).ln();
    let (left, mid, right) = (at(bin - 1), at(bin), at(bin + 1));
    let curve = 2.0f32.mul_add(-mid, left) + right;
    let shift = if curve < 0.0 {
        (0.5 * (left - right) / curve).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    let near: f32 = power[bin.saturating_sub(2)..(bin + 3).min(power.len())]
        .iter()
        .sum();
    Some(((bin as f32 + shift) * step_hz, 100.0 * near / total))
}

fn pitches(samples: &Samples, spectra: &Spectra) -> Vec<Pitch> {
    let per_step = ((PITCH_STEP / spectra.step_s).round() as usize).max(1);
    let length = samples.length().as_secs_f32();
    let mut found: Vec<Pitch> = Vec::new();
    for (i, rows) in spectra.rows.chunks(per_step).enumerate() {
        let from = (i * per_step) as f32 * spectra.step_s;
        let to = (rows.len() as f32)
            .mul_add(spectra.step_s, from)
            .min(length);
        let bounds = |s: f32| ((s * samples.rate() as f32) as usize).min(samples.mono().len());
        if dbfs(rms(&samples.mono()[bounds(from)..bounds(to)])) < PITCH_FLOOR_DBFS {
            continue;
        }
        let Some((hz, share)) = strongest(&add(rows), spectra.step_hz) else {
            continue;
        };
        let (from, to) = (round(from, 2), round(to, 2));
        match found.last_mut() {
            Some(last) if (last.to - from).abs() < 0.02 && (last.hz / hz - 1.0).abs() < 0.03 => {
                last.to = to;
                last.share = last.share.min(round(share, 0));
            }
            _ => found.push(Pitch {
                from,
                to,
                hz: round(hz, i32::from(hz < 1000.0)),
                share: round(share, 0),
            }),
        }
    }
    found
}

fn bands(power: &[f32], step_hz: f32) -> Bands {
    let total: f32 = power.iter().sum();
    if total <= 0.0 {
        return Bands::default();
    }
    let share = |from: f32, to: f32| {
        let sum: f32 = power
            .iter()
            .enumerate()
            .filter(|(i, _)| (from..to).contains(&(*i as f32 * step_hz)))
            .map(|(_, p)| p)
            .sum();
        round(100.0 * sum / total, 1)
    };
    Bands {
        bass: share(0.0, 250.0),
        mid: share(250.0, 2000.0),
        treble: share(2000.0, 6000.0),
        air: share(6000.0, f32::INFINITY),
    }
}

fn rises(samples: &Samples) -> Vec<f32> {
    const BEFORE: usize = 5;
    let hop = (samples.rate() as usize / 100).max(1);
    let levels: Vec<f32> = samples
        .mono()
        .chunks(hop)
        .map(|c| dbfs(rms(c)).max(RISE_FLOOR_DBFS - RISE_DB))
        .collect();
    let mut found = Vec::new();
    let mut next = BEFORE;
    for i in BEFORE..levels.len() {
        let before = levels[i - BEFORE..i]
            .iter()
            .copied()
            .fold(f32::MIN, f32::max);
        if i >= next && levels[i] >= RISE_FLOOR_DBFS && levels[i] - before >= RISE_DB {
            found.push(round(i as f32 * 0.01, 2));
            next = i + 10;
        }
    }
    found
}

fn clipped(mono: &[f32]) -> usize {
    // One full-scale sample is a peak; three in a row is a flat top.
    mono.chunk_by(|a, b| a.abs() >= 0.999 && b.abs() >= 0.999)
        .filter(|run| run.len() >= 3)
        .map(<[f32]>::len)
        .sum()
}

fn loudness(samples: &Samples) -> Option<f32> {
    if !(8000..=384_000).contains(&samples.rate()) {
        return None;
    }
    let mut meter = EbuR128::new(1, samples.rate(), Mode::I).ok()?;
    // As it would be on two speakers, which is how other meters read a mono file.
    meter.set_channel(0, Channel::DualMono).ok()?;
    meter.add_frames_f32(samples.mono()).ok()?;
    let lufs = meter.loudness_global().ok()?;
    lufs.is_finite().then(|| round(lufs as f32, 1))
}

/// Measure a sound.
#[must_use]
pub fn analyse(samples: &Samples) -> Analysis {
    let mono = samples.mono();
    let peak = dbfs(mono.iter().fold(0.0, |m: f32, s| m.max(s.abs())));
    let silent = samples.is_empty() || peak <= SILENT_DBFS;
    let mut found = Analysis {
        seconds: round(samples.length().as_secs_f32(), 2),
        silent,
        peak_dbfs: round(peak, 1),
        rms_dbfs: round(dbfs(rms(mono)), 1),
        loudness_lufs: None,
        clipped_samples: 0,
        pitches: Vec::new(),
        bands: Bands::default(),
        rises: Vec::new(),
    };
    if silent {
        return found;
    }
    let spectra = spectra(samples);
    found.loudness_lufs = loudness(samples);
    found.clipped_samples = clipped(mono);
    found.pitches = pitches(samples, &spectra);
    found.bands = bands(&add(&spectra.rows), spectra.step_hz);
    found.rises = rises(samples);
    found
}
