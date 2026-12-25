//! The crate error.

/// Why a sound was not made.
///
/// `Display` and `Debug` never contain the prompt, the text, a credential or an address.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum AudioError {
    /// The request or a setting is unusable; names the field (`prompt`, `seconds`, `text`,
    /// `voice`, `description`, `line`, `profile`, `base_url`).
    #[error("the request's {0} is not valid")]
    Invalid(&'static str),
    /// The server could not be reached, or isn't ready.
    #[error("the generator could not be reached")]
    Unreachable,
    /// A time limit passed.
    #[error("the generator took too long")]
    Timeout,
    /// The caller cancelled the run.
    #[error("cancelled")]
    Cancelled,
    /// The server failed, or returned something unusable.
    #[error("unusable output: {0}")]
    BadOutput(String),
    /// This generator does not support the operation (listing voices, or reading in a made
    /// one, say).
    #[error("not supported by this generator")]
    Unsupported,
}

impl AudioError {
    /// The stable `snake_case` code: `invalid_request`, `generator_unreachable`, `timeout`,
    /// `cancelled`, `bad_output` or `unsupported`, as in `mbr-imagegen` and `mbr-videogen`.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Invalid(_) => "invalid_request",
            Self::Unreachable => "generator_unreachable",
            Self::Timeout => "timeout",
            Self::Cancelled => "cancelled",
            Self::BadOutput(_) => "bad_output",
            Self::Unsupported => "unsupported",
        }
    }
}

/// `Result` with [`AudioError`].
pub type Result<T, E = AudioError> = std::result::Result<T, E>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_stable() {
        for (error, code) in [
            (AudioError::Invalid("prompt"), "invalid_request"),
            (AudioError::Unreachable, "generator_unreachable"),
            (AudioError::Timeout, "timeout"),
            (AudioError::Cancelled, "cancelled"),
            (AudioError::BadOutput("x".into()), "bad_output"),
            (AudioError::Unsupported, "unsupported"),
        ] {
            assert_eq!(error.code(), code);
        }
    }
}
