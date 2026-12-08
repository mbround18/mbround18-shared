//! The values that cross the crate boundary: limits in, probe facts and
//! failure codes out.
//!
//! Their serde shape is a stored and wire format: [`Limits`] and [`Probe`]
//! are camelCase objects and [`FailureCode`] is a `snake_case` string, so a
//! value written by an older build still reads.

use serde::{Deserialize, Serialize};

/// Default ceiling on a clip's duration, in milliseconds.
pub const MAX_DURATION_MS: u32 = 90_000;
/// Default slack past [`MAX_DURATION_MS`] that still counts as within it.
pub const DURATION_TOLERANCE_MS: u32 = 250;
/// Default ladder steps, by short side, largest first.
pub const LADDER: [u16; 3] = [1080, 720, 480];
/// Default poster short side.
pub const POSTER_SHORT_SIDE: u16 = 720;

/// The ceilings a clip is judged and planned against.
///
/// Serialised camelCase: `{"maxDurationMs":90000,"durationToleranceMs":250,
/// "maxShortSide":1080,"ladder":[1080,720,480],"posterShortSide":720}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    /// The longest clip taken, before tolerance.
    pub max_duration_ms: u32,
    /// How far past `max_duration_ms` a measured duration may run.
    pub duration_tolerance_ms: u32,
    /// Ladder steps above this short side are dropped.
    pub max_short_side: u16,
    /// Ladder steps (short side of each rendition), in any order.
    pub ladder: Vec<u16>,
    /// The poster's short side.
    pub poster_short_side: u16,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_duration_ms: MAX_DURATION_MS,
            duration_tolerance_ms: DURATION_TOLERANCE_MS,
            max_short_side: LADDER[0],
            ladder: LADDER.to_vec(),
            poster_short_side: POSTER_SHORT_SIDE,
        }
    }
}

impl Limits {
    /// The longest measured duration that still counts as within the ceiling.
    #[must_use]
    pub const fn allowed_duration_ms(&self) -> u32 {
        self.max_duration_ms
            .saturating_add(self.duration_tolerance_ms)
    }
}

/// The facts about an accepted clip that leave this crate.
///
/// Serialised camelCase: `durationMs`, `width`, `height`, `hasAudio`,
/// `videoCodec`, `hdr`, `rotation`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Probe {
    /// Duration in milliseconds; 0 when the container does not say.
    pub duration_ms: u32,
    /// Displayed width, after rotation.
    pub width: u32,
    /// Displayed height, after rotation.
    pub height: u32,
    /// Whether the file has an audio stream.
    pub has_audio: bool,
    /// ffprobe's `codec_name` for the video stream (`h264`, `hevc`, ...).
    pub video_codec: String,
    /// PQ or HLG transfer.
    pub hdr: bool,
    /// Display rotation in degrees.
    pub rotation: i32,
}

/// Why a file was refused or could not be processed. Serialised `snake_case`
/// (`too_long`, `unreadable`, ...).
///
/// `TooLong`, `Unreadable` and `UnsupportedFormat` are the file's fault and
/// retrying will not help; the rest are the environment's and may be retried
/// ([`FailureCode::retryable`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum FailureCode {
    /// Longer than [`Limits::allowed_duration_ms`].
    TooLong,
    /// Not a video we can read: wrong container, no video stream, truncated.
    Unreadable,
    /// A video, but in a codec outside [`crate::probe::CODECS`].
    UnsupportedFormat,
    /// ffmpeg or ffprobe failed on a file that probed as acceptable.
    ProcessingFailed,
    /// The caller could not find the original to process.
    OriginalMissing,
    /// ffmpeg or ffprobe ran past its time limit (or stopped making
    /// progress) and was killed.
    Timeout,
    /// The ffmpeg or ffprobe binary could not be started.
    ToolUnavailable,
}

impl FailureCode {
    /// Whether the same input may succeed on another attempt.
    #[must_use]
    pub const fn retryable(self) -> bool {
        matches!(
            self,
            Self::ProcessingFailed | Self::OriginalMissing | Self::Timeout | Self::ToolUnavailable
        )
    }

    /// The serde name: `too_long`, `unreadable`, ...
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TooLong => "too_long",
            Self::Unreadable => "unreadable",
            Self::UnsupportedFormat => "unsupported_format",
            Self::ProcessingFailed => "processing_failed",
            Self::OriginalMissing => "original_missing",
            Self::Timeout => "timeout",
            Self::ToolUnavailable => "tool_unavailable",
        }
    }

    /// A short sentence safe to show the person who uploaded the file.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::TooLong => "this video is longer than allowed",
            Self::Unreadable => "this file could not be read as a video",
            Self::UnsupportedFormat => "this video format isn't supported yet",
            Self::ProcessingFailed
            | Self::OriginalMissing
            | Self::Timeout
            | Self::ToolUnavailable => "this video couldn't be processed; try again later",
        }
    }
}

impl std::fmt::Display for FailureCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A refusal or failure: the code callers branch on, and a detail for logs.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{code}: {detail}")]
pub struct Failure {
    /// What went wrong.
    pub code: FailureCode,
    /// For logs and staff; never shown to the uploader.
    pub detail: String,
}

impl Failure {
    /// A failure with `code` and `detail`.
    pub fn new(code: FailureCode, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: detail.into(),
        }
    }

    /// [`FailureCode::Unreadable`].
    pub fn unreadable(detail: impl Into<String>) -> Self {
        Self::new(FailureCode::Unreadable, detail)
    }

    /// [`FailureCode::ProcessingFailed`].
    pub fn processing(detail: impl Into<String>) -> Self {
        Self::new(FailureCode::ProcessingFailed, detail)
    }
}

/// `Result<T, Failure>`.
pub type Result<T, E = Failure> = std::result::Result<T, E>;
