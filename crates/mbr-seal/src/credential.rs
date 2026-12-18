//! Credentials users bring themselves (API keys, session cookies, OAuth tokens), sealed as MS1
//! and opened as a [`SecretString`].
//!
//! Bind each credential to its owner and kind with the ordinary [`RecordBinding`]:
//! `RecordBinding { table: "user_credentials", id: "<kind or row id>", tenant: Some(user_id), schema_version: 1 }`.
//! A blob copied onto another user's row, or used as another kind, then fails as
//! [`SealError::Tampered`].

use secrecy::{ExposeSecret as _, SecretString};

use crate::{RecordBinding, Result, SealError, Sealer};

/// What a masked hint starts with.
pub const HINT_MASK: &str = "••••";

impl Sealer {
    /// Seals a text credential. The blob is exactly [`Sealer::seal`] of its UTF-8 bytes.
    ///
    /// # Errors
    /// As [`Sealer::seal`].
    pub fn seal_secret(
        &self,
        binding: &RecordBinding<'_>,
        secret: &SecretString,
    ) -> Result<Vec<u8>> {
        self.seal(binding, secret.expose_secret().as_bytes())
    }

    /// Opens a sealed text credential. The plaintext is copied once, into the returned
    /// [`SecretString`], which zeroises on drop; the intermediate buffer is wiped.
    ///
    /// # Errors
    /// As [`Sealer::open`], and [`SealError::Malformed`] when the plaintext is not UTF-8.
    pub fn open_secret(&self, binding: &RecordBinding<'_>, blob: &[u8]) -> Result<SecretString> {
        let plaintext = self.open(binding, blob)?;
        let text = std::str::from_utf8(&plaintext)
            .map_err(|_| SealError::Malformed("sealed credential is not UTF-8"))?;
        Ok(SecretString::from(text))
    }
}

/// A hint for showing which credential is stored: [`HINT_MASK`] followed by the last
/// `min(4, n / 4)` characters of an `n`-character credential. Empty for an empty credential.
#[must_use]
pub fn masked_hint(secret: &SecretString) -> String {
    let text = secret.expose_secret();
    let count = text.chars().count();
    if count == 0 {
        return String::new();
    }
    let shown = (count / 4).min(4);
    let tail: String = text.chars().skip(count - shown).collect();
    format!("{HINT_MASK}{tail}")
}
