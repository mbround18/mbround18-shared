#![allow(dead_code, reason = "each test file uses some of these")]

use std::f32::consts::TAU;

use mbr_audiotap::{Samples, State, Stream};

pub(crate) const RATE: u32 = 48_000;

pub(crate) fn tone(hz: f32, level: f32, seconds: f32) -> Vec<f32> {
    (0..(seconds * RATE as f32) as usize)
        .map(|i| level * (i as f64 * f64::from(hz) * f64::from(TAU) / f64::from(RATE)).sin() as f32)
        .collect()
}

/// Repeatable noise, different for each seed.
pub(crate) fn noise(seed: u64, level: f32, count: usize) -> Vec<f32> {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..count)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            level * ((x >> 40) as f32 / (1u32 << 23) as f32 - 1.0)
        })
        .collect()
}

/// A made-up tune: four notes a second, each with overtones, dying away.
pub(crate) fn tune(seed: u64, seconds: f32) -> Vec<f32> {
    let note = RATE as usize / 4;
    let picks = noise(seed, 1.0, (seconds * 4.0).ceil() as usize);
    picks
        .iter()
        .flat_map(|p| {
            let hz = 220.0 * ((p * 12.0).round() / 12.0).exp2();
            (0..note).map(move |i| {
                let t = i as f32 / RATE as f32;
                let wave: f32 = (1..5)
                    .map(|n| (TAU * hz * n as f32 * t).sin() / n as f32)
                    .sum();
                0.3 * wave * (-6.0 * t).exp()
            })
        })
        .take((seconds * RATE as f32) as usize)
        .collect()
}

pub(crate) fn sound(mono: Vec<f32>) -> Samples {
    Samples::new(RATE, mono)
}

pub(crate) fn playing(id: u64, pid: u32, app: &str) -> Stream {
    Stream {
        id,
        pid: Some(pid),
        app: app.into(),
        state: State::Running,
        volume: 100,
        ..Stream::default()
    }
}
