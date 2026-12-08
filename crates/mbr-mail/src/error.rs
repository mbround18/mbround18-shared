//! The crate error.

/// Why mail could not be configured or sent.
///
/// `Display` never contains a password, an API key, a message body or a server reply that
/// could echo an address; it is safe to log.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum MailError {
    /// The mailer is misconfigured: a missing variable, a bad URL, a provider not compiled in.
    #[error("mail is misconfigured: {0}")]
    Config(String),
    /// A mailbox did not parse, or the recipient list is empty or over the cap.
    #[error("not a usable address: {0}")]
    Address(String),
    /// The message itself is malformed, e.g. a subject containing a line break.
    #[error("message is invalid: {0}")]
    Invalid(String),
    /// The provider refused the message or could not be reached.
    #[error("mail could not be sent: {reason}")]
    Send {
        /// `true` when the same message may succeed later (timeouts, 4xx SMTP, HTTP 429/5xx).
        retryable: bool,
        /// A short, secret-free description.
        reason: String,
    },
}

impl MailError {
    /// `true` only for a [`MailError::Send`] marked retryable.
    #[must_use]
    pub const fn is_retryable(&self) -> bool {
        matches!(
            self,
            Self::Send {
                retryable: true,
                ..
            }
        )
    }

    #[cfg(any(feature = "smtp", feature = "resend"))]
    pub(crate) fn send(retryable: bool, reason: impl Into<String>) -> Self {
        Self::Send {
            retryable,
            reason: reason.into(),
        }
    }
}

/// `Result` with [`MailError`].
pub type Result<T, E = MailError> = std::result::Result<T, E>;
