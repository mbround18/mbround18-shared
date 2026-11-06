//! The current HMAC secret and, during a rotation, the previous one.

use std::time::SystemTime;

use secrecy::SecretString;

/// The secrets a delivery may be signed with.
///
/// `Debug` prints neither value. The previous secret is accepted only while `now` is before its
/// `valid_until`, so a rotation window closes without a restart.
#[derive(Clone)]
pub struct Secrets {
    /// The secret new deliveries are signed with.
    pub current: SecretString,
    /// The secret before the last rotation and the instant it stops being accepted.
    pub previous: Option<(SecretString, SystemTime)>,
}

impl Secrets {
    /// Only `current`; no rotation window.
    #[must_use]
    pub const fn new(current: SecretString) -> Self {
        Self {
            current,
            previous: None,
        }
    }

    /// Keep accepting `previous` until `valid_until`.
    #[must_use]
    pub fn with_previous(mut self, previous: SecretString, valid_until: SystemTime) -> Self {
        self.previous = Some((previous, valid_until));
        self
    }

    /// The previous secret, if it is still inside its window at `now`.
    #[must_use]
    pub fn previous_at(&self, now: SystemTime) -> Option<&SecretString> {
        self.previous
            .as_ref()
            .filter(|(_, until)| now < *until)
            .map(|(secret, _)| secret)
    }
}

impl std::fmt::Debug for Secrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Secrets")
            .field("current", &"<redacted>")
            .field(
                "previous",
                &self
                    .previous
                    .as_ref()
                    .map(|(_, until)| ("<redacted>", until)),
            )
            .finish()
    }
}
