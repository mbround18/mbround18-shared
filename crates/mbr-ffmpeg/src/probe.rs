//! What ffprobe says about a file, and whether it is taken. Pure.
//!
//! One `ffprobe -print_format json` call gives a [`Source`]; [`classify`]
//! refuses it or accepts it as [`Media`], in this order:
//!
//! 1. ffprobe fails: `unreadable` (in [`crate::run`]).
//! 2. The container isn't MOV/MP4 or Matroska/WebM, or there is no real video
//!    stream (cover art doesn't count): `unreadable`.
//! 3. The video codec isn't one we decode: `unsupported_format`.
//! 4. Longer than the ceiling plus tolerance: `too_long`.

use std::{ffi::OsString, path::Path};

use serde::Deserialize;

use crate::types::{Failure, FailureCode, Limits, Probe};

/// ffprobe's `format_name` for the containers we take.
pub const CONTAINERS: &[&str] = &["mov,mp4,m4a,3gp,3g2,mj2", "matroska,webm"];

/// Video codecs we decode. Anything else with a video stream is
/// `unsupported_format`.
pub const CODECS: &[&str] = &["h264", "hevc", "vp9", "av1", "mpeg4", "vp8", "prores"];

/// Transfer characteristics that mean HDR (PQ and HLG).
pub const HDR_TRANSFERS: &[&str] = &["smpte2084", "arib-std-b67"];

/// Exactly what we ask ffprobe for; nothing else is read.
pub const SHOW_ENTRIES: &str = "format=format_name,duration,size,bit_rate,probe_score\
:stream=index,codec_type,codec_name,profile,width,height,pix_fmt,sample_aspect_ratio,\
avg_frame_rate,r_frame_rate,duration,nb_frames,color_range,color_space,color_transfer,\
color_primaries,channels,sample_rate\
:stream_disposition=attached_pic:stream_tags=rotate:stream_side_data=rotation";

/// The ffprobe arguments for `path`.
#[must_use]
pub fn args(path: &Path) -> Vec<OsString> {
    let mut args: Vec<OsString> = [
        "-v",
        "error",
        "-hide_banner",
        "-print_format",
        "json",
        "-show_entries",
        SHOW_ENTRIES,
    ]
    .iter()
    .map(OsString::from)
    .collect();
    args.push(path.as_os_str().to_owned());
    args
}

/// What a file is, as probed. Not yet judged.
#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    /// ffprobe's `format_name`, e.g. `mov,mp4,m4a,3gp,3g2,mj2`.
    pub container: String,
    /// The largest of the format's and the streams' durations; 0 when none is
    /// known (a `MediaRecorder` `WebM`, say).
    pub duration_ms: u32,
    /// Whether any stream is audio.
    pub has_audio: bool,
    /// The first video stream that isn't cover art.
    pub video: Option<Video>,
}

/// The video stream ffprobe reported.
#[derive(Debug, Clone, PartialEq)]
pub struct Video {
    /// ffprobe's `codec_name`.
    pub codec: String,
    /// Stored width, before rotation.
    pub coded_width: u32,
    /// Stored height, before rotation.
    pub coded_height: u32,
    /// Degrees from the display matrix, or the legacy `rotate` tag.
    pub rotation: i32,
    /// Displayed width, after rotation.
    pub width: u32,
    /// Displayed height, after rotation.
    pub height: u32,
    /// Average frame rate, when ffprobe knows it.
    pub fps: Option<f64>,
    /// ffprobe's `color_transfer`, unchecked.
    pub color_transfer: Option<String>,
    /// ffprobe's `color_primaries`, unchecked.
    pub color_primaries: Option<String>,
    /// ffprobe's `color_space`, unchecked.
    pub color_space: Option<String>,
}

impl Video {
    /// PQ (`smpte2084`) or HLG (`arib-std-b67`).
    #[must_use]
    pub fn hdr(&self) -> bool {
        self.color_transfer
            .as_deref()
            .is_some_and(|t| HDR_TRANSFERS.contains(&t))
    }

    /// The smaller displayed dimension.
    #[must_use]
    pub fn short_side(&self) -> u32 {
        self.width.min(self.height)
    }
}

/// An accepted clip: [`classify`] said yes.
#[derive(Debug, Clone, PartialEq)]
pub struct Media {
    /// ffprobe's `format_name`, one of [`CONTAINERS`].
    pub container: String,
    /// As in [`Source::duration_ms`]; within the limits.
    pub duration_ms: u32,
    /// Whether any stream is audio.
    pub has_audio: bool,
    /// The video stream, with a codec from [`CODECS`] and a non-zero size.
    pub video: Video,
}

impl Media {
    /// The facts a caller reports.
    #[must_use]
    pub fn probe(&self) -> Probe {
        Probe {
            duration_ms: self.duration_ms,
            width: self.video.width,
            height: self.video.height,
            has_audio: self.has_audio,
            video_codec: self.video.codec.clone(),
            hdr: self.video.hdr(),
            rotation: self.video.rotation,
        }
    }
}

#[derive(Deserialize)]
struct Raw {
    #[serde(default)]
    streams: Vec<RawStream>,
    format: Option<RawFormat>,
}

#[derive(Deserialize)]
struct RawFormat {
    format_name: Option<String>,
    duration: Option<String>,
}

#[derive(Deserialize)]
struct RawStream {
    codec_type: Option<String>,
    codec_name: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    avg_frame_rate: Option<String>,
    duration: Option<String>,
    color_transfer: Option<String>,
    color_primaries: Option<String>,
    color_space: Option<String>,
    disposition: Option<RawDisposition>,
    tags: Option<RawTags>,
    #[serde(default)]
    side_data_list: Vec<RawSideData>,
}

#[derive(Deserialize)]
struct RawDisposition {
    #[serde(default)]
    attached_pic: u8,
}

#[derive(Deserialize)]
struct RawTags {
    rotate: Option<String>,
}

#[derive(Deserialize)]
struct RawSideData {
    rotation: Option<serde_json::Number>,
}

/// Seconds as ffprobe prints them (`"90.023000"`, or `"N/A"`) to whole ms.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "positive and clamped to u32::MAX before the cast"
)]
fn seconds_to_ms(s: &str) -> Option<u32> {
    let secs: f64 = s.trim().parse().ok()?;
    (secs.is_finite() && secs > 0.0)
        .then(|| (secs * 1000.0).round().min(f64::from(u32::MAX)) as u32)
}

/// Degrees to a whole `i32`, saturating.
#[allow(
    clippy::cast_possible_truncation,
    reason = "clamped to the i32 range before the cast"
)]
fn whole_degrees(r: f64) -> i32 {
    if r.is_finite() {
        r.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
    } else {
        0
    }
}

/// `"30000/1001"` to frames per second.
fn rate(s: &str) -> Option<f64> {
    let (n, d) = s.split_once('/')?;
    let (n, d): (f64, f64) = (n.parse().ok()?, d.parse().ok()?);
    (d > 0.0 && n > 0.0).then_some(n / d)
}

/// Parse ffprobe's JSON (from [`args`]).
///
/// # Errors
///
/// JSON that isn't ffprobe's is [`FailureCode::Unreadable`].
pub fn parse(json: &[u8]) -> Result<Source, Failure> {
    let raw: Raw = serde_json::from_slice(json)
        .map_err(|e| Failure::unreadable(format!("ffprobe output: {e}")))?;

    let format = raw.format.as_ref();
    let durations = format
        .and_then(|f| f.duration.as_deref())
        .into_iter()
        .chain(raw.streams.iter().filter_map(|s| s.duration.as_deref()));
    let duration_ms = durations.filter_map(seconds_to_ms).max().unwrap_or(0);

    let has_audio = raw
        .streams
        .iter()
        .any(|s| s.codec_type.as_deref() == Some("audio"));

    let video = raw
        .streams
        .iter()
        .find(|s| {
            s.codec_type.as_deref() == Some("video")
                && s.disposition.as_ref().is_none_or(|d| d.attached_pic == 0)
        })
        .map(|s| {
            let rotation = s
                .side_data_list
                .iter()
                .find_map(|d| d.rotation.as_ref().and_then(serde_json::Number::as_f64))
                .or_else(|| {
                    s.tags
                        .as_ref()
                        .and_then(|t| t.rotate.as_deref())
                        .and_then(|r| r.trim().parse::<f64>().ok())
                })
                .map_or(0, whole_degrees);
            let (coded_width, coded_height) = (s.width.unwrap_or(0), s.height.unwrap_or(0));
            let (width, height) = if rotation.unsigned_abs() % 180 == 90 {
                (coded_height, coded_width)
            } else {
                (coded_width, coded_height)
            };
            Video {
                codec: s.codec_name.clone().unwrap_or_default(),
                coded_width,
                coded_height,
                rotation,
                width,
                height,
                fps: s.avg_frame_rate.as_deref().and_then(rate),
                color_transfer: s.color_transfer.clone(),
                color_primaries: s.color_primaries.clone(),
                color_space: s.color_space.clone(),
            }
        });

    Ok(Source {
        container: format
            .and_then(|f| f.format_name.clone())
            .unwrap_or_default(),
        duration_ms,
        has_audio,
        video,
    })
}

/// Refuse or accept, in the order in the module docs.
///
/// # Errors
///
/// [`FailureCode::Unreadable`] for a container outside [`CONTAINERS`] or no
/// usable video stream, [`FailureCode::UnsupportedFormat`] for a codec
/// outside [`CODECS`], [`FailureCode::TooLong`] past the limits.
pub fn classify(source: Source, limits: &Limits) -> Result<Media, Failure> {
    if !CONTAINERS.contains(&source.container.as_str()) {
        return Err(Failure::unreadable(format!(
            "not a video: container {:?}",
            source.container
        )));
    }
    let Some(video) = source.video else {
        return Err(Failure::unreadable("not a video: no video stream"));
    };
    if video.width == 0 || video.height == 0 {
        return Err(Failure::unreadable("not a video: no picture size"));
    }
    if !CODECS.contains(&video.codec.as_str()) {
        return Err(Failure::new(
            FailureCode::UnsupportedFormat,
            format!("video codec {:?}", video.codec),
        ));
    }
    check_duration(source.duration_ms, limits)?;
    Ok(Media {
        container: source.container,
        duration_ms: source.duration_ms,
        has_audio: source.has_audio,
        video,
    })
}

/// `too_long` over the ceiling plus tolerance: with the default limits,
/// 90,250 ms passes and 90,251 doesn't.
///
/// # Errors
///
/// [`FailureCode::TooLong`] when `duration_ms` is past
/// [`Limits::allowed_duration_ms`].
pub fn check_duration(duration_ms: u32, limits: &Limits) -> Result<(), Failure> {
    if duration_ms > limits.allowed_duration_ms() {
        return Err(Failure::new(
            FailureCode::TooLong,
            format!("duration {:.1} s", f64::from(duration_ms) / 1000.0),
        ));
    }
    Ok(())
}
