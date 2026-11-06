//! PKCE (RFC 7636), `S256` only.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use mbr_testkit::{RandomSource, RandomSourceExt as _};
use secrecy::{ExposeSecret as _, SecretString};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

/// The only `code_challenge_method` this crate emits or accepts.
pub const METHOD: &str = "S256";

/// The high-entropy secret kept on the pending login: 32 random bytes as 43 base64url chars.
#[derive(Clone, Serialize, Deserialize)]
pub struct Verifier(#[serde(with = "crate::secret_serde")] SecretString);

/// `base64url(SHA-256(verifier))`, sent on the authorization request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Challenge(String);

impl Verifier {
    /// A fresh verifier from `rng`.
    #[must_use]
    pub fn new(rng: &dyn RandomSource) -> Self {
        Self(SecretString::from(
            URL_SAFE_NO_PAD.encode(rng.bytes::<32>()),
        ))
    }

    /// Wrap an existing verifier string (tests, RFC vectors). Not validated.
    #[must_use]
    pub fn from_raw(verifier: impl Into<String>) -> Self {
        Self(SecretString::from(verifier.into()))
    }

    /// The matching `S256` challenge.
    #[must_use]
    pub fn challenge(&self) -> Challenge {
        Challenge(URL_SAFE_NO_PAD.encode(Sha256::digest(self.0.expose_secret().as_bytes())))
    }

    /// The verifier text, for the token request.
    #[must_use]
    pub fn expose(&self) -> &str {
        self.0.expose_secret()
    }
}

impl std::fmt::Debug for Verifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Verifier([REDACTED])")
    }
}

impl Challenge {
    /// The challenge text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for Challenge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
