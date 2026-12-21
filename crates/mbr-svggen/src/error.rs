//! The crate error.

use crate::types::Removed;

/// Why a vector image was not made.
///
/// `Display` and `Debug` never contain the prompt, a credential or a provider address.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum SvgError {
    /// The request is unusable; names the field (`prompt`, `width`, `height`, `style`,
    /// `rounds`, `palette`, `instruction`).
    #[error("the request's {0} is not valid")]
    Invalid(&'static str),
    /// The model or image generator could not be reached.
    #[error("the generator could not be reached")]
    Unreachable,
    /// A time limit passed.
    #[error("the generator took too long")]
    Timeout,
    /// The caller cancelled the run.
    #[error("cancelled")]
    Cancelled,
    /// The image generator ran out of GPU memory.
    #[error("the image generator ran out of GPU memory")]
    OutOfMemory,
    /// The input is not SVG, or a backend returned something unusable.
    #[error("unusable output: {0}")]
    BadOutput(String),
    /// Strict mode: the document holds content the vector-only policy refuses.
    #[error("the document holds content that is not vector-only ({} kinds)", .0.len())]
    PolicyViolation(Vec<Removed>),
    /// The document is over a limit (`bytes`, `elements`, `depth` or `paths`).
    #[error("the document is over its {limit} limit ({value})")]
    TooComplex {
        /// Which limit.
        limit: &'static str,
        /// The value found.
        value: u64,
    },
    /// Every authoring round failed to produce a usable document.
    #[error("no round produced a usable document")]
    NoValidRound,
    /// This generator does not support the operation (for example `revise` on a trace).
    #[error("not supported by this generator")]
    Unsupported,
}

impl SvgError {
    /// The stable `snake_case` code: `invalid_request`, `generator_unreachable`, `timeout`,
    /// `cancelled`, `out_of_memory`, `bad_output`, `policy_violation`, `too_complex`,
    /// `no_valid_round` or `unsupported`. The shared ones match `mbr-imagegen`'s.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Invalid(_) => "invalid_request",
            Self::Unreachable => "generator_unreachable",
            Self::Timeout => "timeout",
            Self::Cancelled => "cancelled",
            Self::OutOfMemory => "out_of_memory",
            Self::BadOutput(_) => "bad_output",
            Self::PolicyViolation(_) => "policy_violation",
            Self::TooComplex { .. } => "too_complex",
            Self::NoValidRound => "no_valid_round",
            Self::Unsupported => "unsupported",
        }
    }
}

/// `Result` with [`SvgError`].
pub type Result<T, E = SvgError> = std::result::Result<T, E>;

#[cfg(feature = "trace")]
impl From<mbr_imagegen::GenerateError> for SvgError {
    fn from(e: mbr_imagegen::GenerateError) -> Self {
        use mbr_imagegen::GenerateError as G;
        match e {
            G::Unreachable => Self::Unreachable,
            G::Timeout => Self::Timeout,
            G::Cancelled => Self::Cancelled,
            G::OutOfMemory => Self::OutOfMemory,
            G::Invalid(field) => Self::Invalid(field),
            other => Self::BadOutput(format!("image generator: {}", other.code())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_stable() {
        let cases = [
            (SvgError::Invalid("prompt"), "invalid_request"),
            (SvgError::Unreachable, "generator_unreachable"),
            (SvgError::Timeout, "timeout"),
            (SvgError::Cancelled, "cancelled"),
            (SvgError::OutOfMemory, "out_of_memory"),
            (SvgError::BadOutput("x".into()), "bad_output"),
            (SvgError::PolicyViolation(Vec::new()), "policy_violation"),
            (
                SvgError::TooComplex {
                    limit: "bytes",
                    value: 1,
                },
                "too_complex",
            ),
            (SvgError::NoValidRound, "no_valid_round"),
            (SvgError::Unsupported, "unsupported"),
        ];
        for (error, code) in cases {
            assert_eq!(error.code(), code);
        }
    }
}
