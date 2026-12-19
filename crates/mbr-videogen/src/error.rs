//! The crate error. Its codes match `mbr_imagegen::GenerateError::code()`, so a consumer that
//! runs both generators reports one set of codes.

/// Why a clip was not made.
///
/// `Display` and `Debug` never contain a description, a negative description, an input
/// picture or a model path: safe to log and to return to a client.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum VideoError {
    /// The device was lost, or the generator's worker has stopped.
    #[error("the video generator could not be reached")]
    Unreachable,
    /// The GPU is held by another job, or this generator is already making a clip.
    #[error("the video generator is busy")]
    Busy,
    /// The run ran out of GPU memory. The generator stays usable.
    #[error("the video generator ran out of GPU memory")]
    OutOfMemory,
    /// A time limit passed (for adapters with a deadline).
    #[error("the video generator took too long")]
    Timeout,
    /// The caller cancelled the run.
    #[error("cancelled")]
    Cancelled,
    /// The clip is larger than the byte cap, the input picture is not a picture, or the
    /// encoder failed.
    #[error("the video generator could not produce a usable clip: {0}")]
    BadOutput(String),
    /// An unexpected internal failure (its first line, with no paths).
    #[error("the video generator failed unexpectedly: {0}")]
    Protocol(String),
    /// The request is unusable; names the field (`width`, `height`, `frames`, `fps`,
    /// `max_bytes`, `size` or `input picture`).
    #[error("the request's {0} is not valid")]
    Invalid(&'static str),
    /// The frame count is not one the model makes; names the nearest that are.
    #[error("frame count {requested} is not valid; use {below} or {above}")]
    InvalidFrames {
        /// The count asked for.
        requested: u32,
        /// The nearest valid count at or below it.
        below: u32,
        /// The nearest valid count at or above it.
        above: u32,
    },
    /// The clip is longer than this generator makes; names the most frames it allows.
    #[error("the clip is too long: this generator makes at most {max_frames} frames")]
    TooLong {
        /// The most frames the generator makes, cross-fade included.
        max_frames: u32,
    },
    /// The image generator refused the picture (a scene passes it on); the reason has the
    /// description redacted, as `mbr_imagegen::GenerateError::Refused` does.
    #[error("the picture was refused: {0}")]
    Refused(String),
}

impl VideoError {
    /// The stable `snake_case` code: `generator_unreachable`, `workflow_refused`,
    /// `out_of_memory`, `bad_output`, `cancelled`, `timeout` or `other`, as
    /// `mbr_imagegen::GenerateError::code()` gives.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Unreachable => "generator_unreachable",
            Self::Refused(_) => "workflow_refused",
            Self::OutOfMemory => "out_of_memory",
            Self::BadOutput(_) => "bad_output",
            Self::Cancelled => "cancelled",
            Self::Timeout => "timeout",
            Self::Busy
            | Self::Protocol(_)
            | Self::Invalid(_)
            | Self::InvalidFrames { .. }
            | Self::TooLong { .. } => "other",
        }
    }
}

/// `Result` with [`VideoError`].
pub type Result<T, E = VideoError> = std::result::Result<T, E>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_variants_have_stable_codes_and_plain_text() {
        let long = VideoError::TooLong { max_frames: 265 };
        assert_eq!(long.code(), "other");
        assert_eq!(
            long.to_string(),
            "the clip is too long: this generator makes at most 265 frames"
        );
        let refused = VideoError::Refused("policy".into());
        assert_eq!(refused.code(), "workflow_refused");
        assert_eq!(refused.to_string(), "the picture was refused: policy");
    }
}
