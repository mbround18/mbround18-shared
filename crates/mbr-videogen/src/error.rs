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
}

impl VideoError {
    /// The stable `snake_case` code: `generator_unreachable`, `out_of_memory`, `bad_output`,
    /// `cancelled`, `timeout` or `other`, as `mbr_imagegen::GenerateError::code()` gives.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Unreachable => "generator_unreachable",
            Self::OutOfMemory => "out_of_memory",
            Self::BadOutput(_) => "bad_output",
            Self::Cancelled => "cancelled",
            Self::Timeout => "timeout",
            Self::Busy | Self::Protocol(_) | Self::Invalid(_) | Self::InvalidFrames { .. } => {
                "other"
            }
        }
    }
}

/// `Result` with [`VideoError`].
pub type Result<T, E = VideoError> = std::result::Result<T, E>;
