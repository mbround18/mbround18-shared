//! The crate error and the redaction applied to every free-text reason.

/// The longest free-text reason an error carries, in characters.
pub const MAX_REASON_CHARS: usize = 200;

/// Why a picture was not made.
///
/// `Display` and `Debug` never contain the backend address, a credential, the prompt or the
/// negative prompt: adapters build every free-text reason through [`redact`]. Safe to log and
/// to return to a client.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum GenerateError {
    /// Nothing answered at the generator's address.
    #[error("the image generator could not be reached")]
    Unreachable,
    /// The generator would not take the run now.
    #[error("the image generator is busy")]
    Busy,
    /// The generator rejected the workflow or the run failed in it.
    #[error("the image generator refused the workflow: {0}")]
    Refused(String),
    /// The run ran out of GPU memory.
    #[error("the image generator ran out of GPU memory")]
    OutOfMemory,
    /// A connect or request time limit passed.
    #[error("the image generator took too long")]
    Timeout,
    /// The caller cancelled the run.
    #[error("cancelled")]
    Cancelled,
    /// The result is missing, not an image or larger than the byte cap.
    #[error("the image generator returned something that is not a usable picture: {0}")]
    BadOutput(String),
    /// The generator answered in a way the adapter does not understand.
    #[error("the image generator answered unexpectedly: {0}")]
    Protocol(String),
    /// The request is unusable; names the field (`width`, `height`, `max_bytes`, `references`,
    /// `size` or `upscale target`).
    #[error("the request's {0} is not valid")]
    Invalid(&'static str),
}

impl GenerateError {
    /// The stable `snake_case` code: `generator_unreachable`, `workflow_refused`,
    /// `out_of_memory`, `bad_output`, `cancelled`, `timeout` or `other`.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Unreachable => "generator_unreachable",
            Self::Refused(_) => "workflow_refused",
            Self::OutOfMemory => "out_of_memory",
            Self::BadOutput(_) => "bad_output",
            Self::Cancelled => "cancelled",
            Self::Timeout => "timeout",
            Self::Busy | Self::Protocol(_) | Self::Invalid(_) => "other",
        }
    }
}

/// `Result` with [`GenerateError`].
pub type Result<T, E = GenerateError> = std::result::Result<T, E>;

/// `reason` with every non-empty `secret` replaced by `[redacted]`, cut to [`MAX_REASON_CHARS`].
///
/// Adapters pass the prompt, the negative prompt and the backend address; a consumer's own
/// adapter should do the same.
#[must_use]
pub fn redact(reason: &str, secrets: &[&str]) -> String {
    let mut clean = reason.to_owned();
    for secret in secrets.iter().filter(|s| !s.trim().is_empty()) {
        clean = clean.replace(secret, "[redacted]");
    }
    clean.chars().take(MAX_REASON_CHARS).collect()
}
