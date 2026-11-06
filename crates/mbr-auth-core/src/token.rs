//! Opaque tokens and their stored hashes.
//!
//! A session token is 32 random bytes rendered as unpadded base64url (43 chars). Stores only
//! ever see [`TokenHash`], the lowercase hex SHA-256 of the token text, which is also the
//! format the fathom `keel` schema already uses (research R2).

use std::fmt;
use std::str::FromStr;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use mbr_testkit::{RandomSource, RandomSourceExt as _};
use secrecy::{ExposeSecret as _, SecretString};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

/// Domain separator mixed into the CSRF derivation so a leaked CSRF token reveals nothing
/// about the session hash it came from.
const CSRF_DOMAIN: &[u8] = b"mbr-auth-csrf-v1";

/// 32 random bytes as unpadded base64url.
#[must_use]
pub fn random_token(rng: &dyn RandomSource) -> SecretString {
    SecretString::from(URL_SAFE_NO_PAD.encode(rng.bytes::<32>()))
}

/// Lowercase hex SHA-256 of a token: the only form a store persists.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct TokenHash(String);

impl TokenHash {
    /// Hash a token.
    #[must_use]
    pub fn of(token: &SecretString) -> Self {
        Self(hex(&Sha256::digest(token.expose_secret().as_bytes())))
    }

    /// Hash arbitrary text (recovery codes, API keys) with the same function.
    #[must_use]
    pub fn of_str(text: &str) -> Self {
        Self(hex(&Sha256::digest(text.as_bytes())))
    }

    /// The 64-char hex string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The CSRF token paired with this session: `hex(SHA-256("mbr-auth-csrf-v1" || hash))`.
    #[must_use]
    pub fn csrf_token(&self) -> String {
        let mut h = Sha256::new();
        h.update(CSRF_DOMAIN);
        h.update(self.0.as_bytes());
        hex(&h.finalize())
    }
}

/// Alias kept for callers that read the data model literally.
#[must_use]
pub fn token_hash(token: &SecretString) -> TokenHash {
    TokenHash::of(token)
}

fn hex(bytes: &[u8]) -> String {
    use fmt::Write as _;
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        // Writing to a String cannot fail.
        let _ = write!(s, "{b:02x}");
    }
    s
}

impl fmt::Display for TokenHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for TokenHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TokenHash({}…)", &self.0[..8])
    }
}

/// A string that is not 64 lowercase hex characters.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("token hash must be 64 lowercase hex characters")]
pub struct InvalidTokenHash;

impl FromStr for TokenHash {
    type Err = InvalidTokenHash;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            Ok(Self(s.to_owned()))
        } else {
            Err(InvalidTokenHash)
        }
    }
}

impl TryFrom<String> for TokenHash {
    type Error = InvalidTokenHash;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

impl From<TokenHash> for String {
    fn from(h: TokenHash) -> Self {
        h.0
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use mbr_testkit::FakeRandom;

    use super::*;

    #[test]
    fn random_token_is_43_base64url_chars() {
        let rng = FakeRandom::from_seed(1);
        let t = random_token(&rng);
        let s = t.expose_secret();
        assert_eq!(s.len(), 43);
        assert!(
            s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        );
        assert_ne!(s, random_token(&rng).expose_secret());
    }

    #[test]
    fn hash_is_sha256_hex_of_token_text() {
        // echo -n "abc" | sha256sum
        let h = TokenHash::of(&SecretString::from("abc"));
        assert_eq!(
            h.as_str(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(h.to_string(), h.as_str());
        assert_eq!(format!("{h:?}"), "TokenHash(ba7816bf…)");
    }

    #[test]
    fn csrf_derivation_is_domain_separated_sha256() {
        let h = TokenHash::of(&SecretString::from("abc"));
        // sha256("mbr-auth-csrf-v1" || "ba78…15ad") — pinned so the TS package can match it.
        let csrf = h.csrf_token();
        let expected = hex(&Sha256::digest(
            [CSRF_DOMAIN, h.as_str().as_bytes()].concat(),
        ));
        assert_eq!(csrf, expected);
        assert_eq!(csrf.len(), 64);
        assert_ne!(csrf, h.as_str());
    }

    #[test]
    fn from_str_requires_64_lowercase_hex() {
        let ok = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(ok.parse::<TokenHash>().unwrap().as_str(), ok);
        assert_eq!(
            ok.to_uppercase().parse::<TokenHash>(),
            Err(InvalidTokenHash)
        );
        assert_eq!(ok[..63].parse::<TokenHash>(), Err(InvalidTokenHash));
        let json = serde_json::to_string(&ok.parse::<TokenHash>().unwrap()).unwrap();
        assert_eq!(json, format!("\"{ok}\""));
        assert!(serde_json::from_str::<TokenHash>("\"zz\"").is_err());
    }
}
