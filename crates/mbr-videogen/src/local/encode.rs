//! RGB frames to an H.264 MP4, in pure Rust (research R3).
//!
//! `rusty_h264-encoder` codes the frames (High profile, 4:2:0, average-bitrate mode) and
//! `muxide` writes them into an MP4 with the index first (fast start), so a browser can play
//! the clip before it has all of it.

use bytes::Bytes;
use muxide::api::{Muxer, MuxerBuilder, VideoCodec};
use rusty_h264_common::YuvFrame;
use rusty_h264_encoder::{Encoder, EncoderConfig, Preset};

use crate::{Result, VideoError};

/// Frames between forced keyframes: two seconds at 24 fps.
const GOP: u32 = 48;

/// One RGB8 frame: `width × height × 3` bytes, row by row.
#[derive(Debug, Clone, Copy)]
pub struct RgbFrame<'a> {
    /// Width in pixels; even.
    pub width: u32,
    /// Height in pixels; even.
    pub height: u32,
    /// The pixels, `width × height × 3` bytes.
    pub data: &'a [u8],
}

/// The bitrate used when none is set: `0.3 × width × height × 24` bits per second (about
/// 2.8 Mb/s at 768 × 512).
#[must_use]
pub fn default_bitrate(width: u32, height: u32) -> u32 {
    let bits = u64::from(width) * u64::from(height) * 24 * 3 / 10;
    u32::try_from(bits).unwrap_or(u32::MAX)
}

/// Encodes `frames` as an H.264 MP4 at `fps`, at `bitrate` bits per second (0 for
/// [`default_bitrate`]). The same frames give the same bytes.
///
/// # Errors
/// [`VideoError::Invalid`] naming `frames` (none, or not all one even size with the right
/// byte count) or `fps` (outside 1 to 60); [`VideoError::BadOutput`] when the clip is larger
/// than `max_bytes` or the encoder fails.
pub fn encode_mp4(
    frames: &[RgbFrame<'_>],
    fps: u32,
    bitrate: u32,
    max_bytes: u64,
) -> Result<Bytes> {
    let (width, height) = check_frames(frames)?;
    if fps == 0 || fps > crate::MAX_FPS {
        return Err(VideoError::Invalid("fps"));
    }
    let units = encode_h264(frames, fps, bitrate)?;
    let mut out = Vec::new();
    let mut mux = MuxerBuilder::new(&mut out)
        .video(VideoCodec::H264, width, height, f64::from(fps))
        .with_fast_start(true)
        .build()
        .map_err(|e| mux_error(&e))?;
    let mut sink = AccessUnits::new(&mut mux, fps);
    for unit in &units {
        sink.push(unit)?;
    }
    if sink.written != frames.len() {
        return Err(VideoError::BadOutput(format!(
            "the encoder returned {} of {} frames",
            sink.written,
            frames.len()
        )));
    }
    mux.finish().map_err(|e| mux_error(&e))?;
    if out.len() as u64 > max_bytes {
        return Err(VideoError::BadOutput(
            "the clip is larger than the byte cap".into(),
        ));
    }
    Ok(Bytes::from(out))
}

fn check_frames(frames: &[RgbFrame<'_>]) -> Result<(u32, u32)> {
    let first = frames.first().ok_or(VideoError::Invalid("frames"))?;
    let (w, h) = (first.width, first.height);
    let size = (w as usize) * (h as usize) * 3;
    let usable = w > 0 && h > 0 && w % 2 == 0 && h % 2 == 0;
    if !usable
        || frames
            .iter()
            .any(|f| f.width != w || f.height != h || f.data.len() != size)
    {
        return Err(VideoError::Invalid("frames"));
    }
    Ok((w, h))
}

/// The frames as H.264 Annex-B output, one entry per encoder call plus the final flush. An
/// entry may hold no access unit, one, or several.
pub(crate) fn encode_h264(frames: &[RgbFrame<'_>], fps: u32, bitrate: u32) -> Result<Vec<Vec<u8>>> {
    let (width, height) = check_frames(frames)?;
    let mut cfg = EncoderConfig::new(width as usize, height as usize);
    cfg.preset = Preset::Balanced;
    cfg.gop_size = GOP;
    cfg.bitrate = if bitrate == 0 {
        default_bitrate(width, height)
    } else {
        bitrate
    };
    // Exact for every allowed rate (1 to 60).
    #[allow(clippy::cast_precision_loss)]
    {
        cfg.framerate = fps as f32;
    }
    let mut encoder = Encoder::new(cfg).map_err(|_| encode_error())?;
    let mut out = Vec::with_capacity(frames.len() + 1);
    for frame in frames {
        out.push(
            encoder
                .try_encode(&to_i420(frame))
                .map_err(|_| encode_error())?,
        );
    }
    out.push(encoder.try_flush().map_err(|_| encode_error())?);
    Ok(out)
}

fn encode_error() -> VideoError {
    VideoError::BadOutput("the encoder failed".into())
}

fn mux_error(e: &muxide::api::MuxerError) -> VideoError {
    VideoError::BadOutput(mbr_imagegen::redact(&format!("the muxer failed: {e}"), &[]))
}

/// RGB8 to I420 with BT.601 limited-range coefficients; chroma from each 2 × 2 block's mean.
pub(crate) fn to_i420(frame: &RgbFrame<'_>) -> YuvFrame {
    let (w, h) = (frame.width as usize, frame.height as usize);
    let rgb = |col: usize, row: usize| {
        let at = (row * w + col) * 3;
        [0, 1, 2].map(|c| i32::from(frame.data[at + c]))
    };
    let mut y_plane = Vec::with_capacity(w * h);
    for row in 0..h {
        for col in 0..w {
            let [red, green, blue] = rgb(col, row);
            y_plane.push(clamp_u8(
                ((66 * red + 129 * green + 25 * blue + 128) >> 8) + 16,
            ));
        }
    }
    let mut u_plane = Vec::with_capacity(w * h / 4);
    let mut v_plane = Vec::with_capacity(w * h / 4);
    for row in (0..h).step_by(2) {
        for col in (0..w).step_by(2) {
            let mut sum = [0; 3];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let px = rgb(col + dx, row + dy);
                for c in 0..3 {
                    sum[c] += px[c];
                }
            }
            let [red, green, blue] = sum.map(|s| (s + 2) / 4);
            u_plane.push(clamp_u8(
                ((-38 * red - 74 * green + 112 * blue + 128) >> 8) + 128,
            ));
            v_plane.push(clamp_u8(
                ((112 * red - 94 * green - 18 * blue + 128) >> 8) + 128,
            ));
        }
    }
    YuvFrame {
        width: w,
        height: h,
        y: y_plane,
        u: u_plane,
        v: v_plane,
    }
}

fn clamp_u8(v: i32) -> u8 {
    u8::try_from(v.clamp(0, 255)).unwrap_or(u8::MAX)
}

/// Writes access units to the muxer in order, timing each from its index.
struct AccessUnits<'m, W: std::io::Write> {
    mux: &'m mut Muxer<W>,
    fps: u32,
    written: usize,
}

impl<'m, W: std::io::Write> AccessUnits<'m, W> {
    const fn new(mux: &'m mut Muxer<W>, fps: u32) -> Self {
        Self {
            mux,
            fps,
            written: 0,
        }
    }

    /// Splits one encoder output into access units and writes each. An empty output (the
    /// encoder buffering) writes nothing: the muxer rejects empty frames.
    fn push(&mut self, output: &[u8]) -> Result<()> {
        for unit in split_access_units(output) {
            #[allow(clippy::cast_precision_loss)] // frame counts are far below 2^52
            let pts = self.written as f64 / f64::from(self.fps);
            self.mux
                .write_video(pts, unit, is_idr(unit))
                .map_err(|e| mux_error(&e))?;
            self.written += 1;
        }
        Ok(())
    }
}

/// The NAL units of an Annex-B stream: (start of the start code, start of the NAL header).
fn nal_starts(data: &[u8]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            let code = if i > 0 && data[i - 1] == 0 { i - 1 } else { i };
            out.push((code, i + 3));
            i += 3;
        } else {
            i += 1;
        }
    }
    out
}

/// Splits Annex-B bytes into access units (H.264 7.4.1.2.3): a new unit starts at an access
/// unit delimiter, SEI, SPS or PPS after a picture's slices, or at a slice whose
/// `first_mb_in_slice` is 0 once the current unit has a slice.
pub(crate) fn split_access_units(data: &[u8]) -> Vec<&[u8]> {
    let nals = nal_starts(data);
    let mut units = Vec::new();
    let mut unit_start = None;
    let mut has_slice = false;
    for &(code, header) in &nals {
        let Some(&first) = data.get(header) else {
            continue;
        };
        let kind = first & 0x1f;
        let is_slice = kind == 1 || kind == 5;
        let starts_picture = is_slice && data.get(header + 1).is_some_and(|b| b & 0x80 != 0);
        let opens_unit = matches!(kind, 6..=9 | 14..=18) || starts_picture;
        if has_slice && opens_unit {
            if let Some(start) = unit_start {
                units.push(&data[start..code]);
            }
            unit_start = Some(code);
            has_slice = false;
        }
        if unit_start.is_none() {
            unit_start = Some(code);
        }
        has_slice |= is_slice;
    }
    if let Some(start) = unit_start
        && has_slice
    {
        units.push(&data[start..]);
    }
    units
}

/// Whether an access unit holds an IDR slice.
fn is_idr(unit: &[u8]) -> bool {
    nal_starts(unit)
        .iter()
        .any(|&(_, h)| unit.get(h).is_some_and(|b| b & 0x1f == 5))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    /// A deterministic moving gradient.
    pub(crate) fn gradient(w: u32, h: u32, n: u32) -> Vec<Vec<u8>> {
        (0..n)
            .map(|t| {
                let mut data = Vec::with_capacity((w * h * 3) as usize);
                for row in 0..h {
                    for col in 0..w {
                        let px = [
                            (col + 4 * t) % 256,
                            (row + 2 * t) % 256,
                            col.midpoint(row) % 256,
                        ];
                        data.extend(px.map(|c| u8::try_from(c).unwrap()));
                    }
                }
                data
            })
            .collect()
    }

    fn frames(data: &[Vec<u8>], w: u32, h: u32) -> Vec<RgbFrame<'_>> {
        data.iter()
            .map(|d| RgbFrame {
                width: w,
                height: h,
                data: d,
            })
            .collect()
    }

    #[test]
    fn empty_outputs_write_nothing() {
        let mut out = Vec::new();
        let mut mux = MuxerBuilder::new(&mut out)
            .video(VideoCodec::H264, 64, 64, 24.0)
            .build()
            .unwrap();
        let mut sink = AccessUnits::new(&mut mux, 24);
        sink.push(&[]).unwrap();
        assert_eq!(sink.written, 0);
        assert_eq!(split_access_units(&[]), Vec::<&[u8]>::new());
    }

    #[test]
    fn splits_concatenated_access_units() {
        // SPS, PPS, IDR slice | non-IDR slice (first_mb 0) | non-IDR slice (first_mb 0)
        let stream: Vec<u8> = [
            &[0, 0, 0, 1, 0x67, 0x42][..],
            &[0, 0, 0, 1, 0x68, 0xce],
            &[0, 0, 0, 1, 0x65, 0x88, 0x84],
            &[0, 0, 1, 0x41, 0x9a, 0x02],
            &[0, 0, 0, 1, 0x41, 0x9b, 0x03],
        ]
        .concat();
        let units = split_access_units(&stream);
        assert_eq!(units.len(), 3);
        assert!(is_idr(units[0]) && !is_idr(units[1]) && !is_idr(units[2]));
        assert_eq!(units[0].len(), 6 + 6 + 7);
        assert_eq!(units.iter().map(|u| u.len()).sum::<usize>(), stream.len());
    }

    #[test]
    fn decodes_back_at_35_db_or_better() {
        let (w, h) = (256, 256);
        let data = gradient(w, h, 9);
        let input = frames(&data, w, h);
        let stream = encode_h264(&input, 24, 500_000).unwrap().concat();
        let decoded = rusty_h264_decoder::Decoder::new()
            .decode_stream(&stream)
            .unwrap();
        assert_eq!(decoded.len(), 9);
        let mut total = 0.0;
        for (frame, out) in input.iter().zip(&decoded) {
            let reference = to_i420(frame);
            #[allow(clippy::cast_precision_loss)]
            let mse = reference
                .y
                .iter()
                .zip(&out.y)
                .map(|(&a, &b)| (f64::from(a) - f64::from(b)).powi(2))
                .sum::<f64>()
                / reference.y.len() as f64;
            total += (255.0_f64.powi(2) / mse.max(1e-9))
                .log10()
                .mul_add(10.0, 0.0);
        }
        let psnr = total / 9.0;
        assert!(psnr >= 35.0, "mean luma PSNR {psnr:.1} dB");
    }
}
