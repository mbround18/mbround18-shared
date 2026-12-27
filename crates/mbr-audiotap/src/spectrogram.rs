use std::io::Cursor;

use image::{ImageFormat, Rgb, RgbImage};

use crate::{Error, Result, Samples, analysis::spectra};

const HEIGHT: u32 = 256;
const MAX_WIDTH: usize = 800;
const RANGE_DB: f32 = 80.0;

/// Dark blue, purple, orange, pale yellow.
fn colour(level: f32) -> Rgb<u8> {
    const STOPS: [[f32; 3]; 4] = [
        [8.0, 8.0, 32.0],
        [120.0, 28.0, 110.0],
        [240.0, 110.0, 40.0],
        [255.0, 250.0, 200.0],
    ];
    let x = level.clamp(0.0, 1.0) * 3.0;
    let i = (x as usize).min(2);
    let part = x - i as f32;
    Rgb(std::array::from_fn(|c| {
        (STOPS[i + 1][c] - STOPS[i][c]).mul_add(part, STOPS[i][c]) as u8
    }))
}

/// A picture of the sound as PNG: time to the right, pitch upwards from 40 Hz to half the
/// rate on a musical scale, brighter for louder. At most 800 by 256 pixels.
///
/// # Errors
///
/// [`Error::TooShort`] when there is nothing to draw.
pub fn spectrogram_png(samples: &Samples) -> Result<Vec<u8>> {
    let spectra = spectra(samples);
    if samples.is_empty() || spectra.rows.is_empty() {
        return Err(Error::TooShort("there is nothing to draw"));
    }
    let loudest = spectra
        .rows
        .iter()
        .flatten()
        .fold(1e-12f32, |m, v| m.max(*v));
    let per_column = spectra.rows.len().div_ceil(MAX_WIDTH);
    let columns: Vec<_> = spectra.rows.chunks(per_column).collect();
    let octaves = (samples.rate() as f32 / 2.0 / 40.0).max(2.0).log2();
    let bin = |y: f32| {
        let hz = 40.0 * (y / HEIGHT as f32 * octaves).exp2();
        (hz / spectra.step_hz) as usize
    };
    let picture = RgbImage::from_fn(columns.len() as u32, HEIGHT, |x, y| {
        let up = (HEIGHT - 1 - y) as f32;
        let last = columns[x as usize][0].len() - 1;
        let (from, to) = (bin(up).min(last), bin(up + 1.0).min(last));
        let power = columns[x as usize]
            .iter()
            .flat_map(|row| &row[from..=to])
            .fold(0.0f32, |m, v| m.max(*v));
        let below = -10.0 * (power / loudest).max(1e-12).log10();
        colour(1.0 - below / RANGE_DB)
    });
    let mut png = Cursor::new(Vec::new());
    picture
        .write_to(&mut png, ImageFormat::Png)
        .map_err(|e| Error::Backend(e.to_string()))?;
    Ok(png.into_inner())
}
