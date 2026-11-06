//! Recovery codes: ten 80-bit codes in Crockford base32, stored hashed.

use std::fmt;
use std::future::Future;
use std::time::SystemTime;

use mbr_testkit::{RandomSource, RandomSourceExt as _};
use secrecy::{ExposeSecret as _, SecretString};

use crate::error::{AuthError, StoreError};
use crate::identity::UserId;
use crate::token::TokenHash;

/// Crockford base32 alphabet (no I, L, O, U).
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// Characters per code: 16 × 5 bits = 80 bits.
const CODE_LEN: usize = 16;

/// One recovery code in display form `XXXXXXXX-XXXXXXXX`.
#[derive(Clone)]
pub struct RecoveryCode(SecretString);

impl RecoveryCode {
    /// The display form, to show the user exactly once.
    #[must_use]
    pub fn expose(&self) -> &str {
        self.0.expose_secret()
    }

    /// The hash to store.
    #[must_use]
    pub fn hash(&self) -> TokenHash {
        RecoveryCodes::hash(&RecoveryCodes::normalise(self.expose()).unwrap_or_default())
    }
}

impl fmt::Debug for RecoveryCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RecoveryCode([REDACTED])")
    }
}

/// Generation, normalisation and hashing of recovery codes.
pub struct RecoveryCodes;

impl RecoveryCodes {
    /// How many codes a user gets.
    pub const COUNT: usize = 10;

    /// Generate [`Self::COUNT`] codes.
    #[must_use]
    pub fn generate(rng: &dyn RandomSource) -> Vec<RecoveryCode> {
        (0..Self::COUNT)
            .map(|_| {
                let bytes = rng.bytes::<CODE_LEN>();
                let mut s = String::with_capacity(CODE_LEN + 1);
                for (i, b) in bytes.iter().enumerate() {
                    if i == CODE_LEN / 2 {
                        s.push('-');
                    }
                    s.push(char::from(ALPHABET[usize::from(b & 0x1f)]));
                }
                RecoveryCode(SecretString::from(s))
            })
            .collect()
    }

    /// Canonical form of user input: uppercase, hyphens and spaces stripped, `O→0`, `I/L→1`.
    ///
    /// # Errors
    /// [`AuthError::InvalidRecoveryCode`] on the wrong length or a character outside the alphabet.
    pub fn normalise(input: &str) -> Result<String, AuthError> {
        let mut out = String::with_capacity(CODE_LEN);
        for c in input.chars() {
            let c = match c.to_ascii_uppercase() {
                '-' | ' ' => continue,
                'O' => '0',
                'I' | 'L' => '1',
                c => c,
            };
            if !c.is_ascii() || !ALPHABET.contains(&(c as u8)) {
                return Err(AuthError::InvalidRecoveryCode);
            }
            out.push(c);
        }
        if out.len() == CODE_LEN {
            Ok(out)
        } else {
            Err(AuthError::InvalidRecoveryCode)
        }
    }

    /// Hash a normalised code.
    #[must_use]
    pub fn hash(normalised: &str) -> TokenHash {
        TokenHash::of_str(normalised)
    }
}

/// Persistence for recovery codes (hashes only).
pub trait RecoveryCodeStore: Send + Sync + 'static {
    /// Replace every code of `user` with `hashes`.
    fn replace_all(
        &self,
        user: &UserId,
        hashes: &[TokenHash],
        now: SystemTime,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;
    /// Mark used and return the owner; `None` if unknown or already used.
    fn consume(
        &self,
        hash: &TokenHash,
        now: SystemTime,
    ) -> impl Future<Output = Result<Option<UserId>, StoreError>> + Send;
    /// Remaining unused codes.
    fn unused_count(&self, user: &UserId) -> impl Future<Output = Result<u32, StoreError>> + Send;
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use mbr_testkit::FakeRandom;

    use super::*;

    #[test]
    fn generate_ten_formatted_codes() {
        let codes = RecoveryCodes::generate(&FakeRandom::from_seed(5));
        assert_eq!(codes.len(), 10);
        for c in &codes {
            let s = c.expose();
            assert_eq!(s.len(), 17);
            assert_eq!(&s[8..9], "-");
            assert!(
                s.bytes()
                    .filter(|&b| b != b'-')
                    .all(|b| ALPHABET.contains(&b))
            );
            assert_eq!(
                c.hash(),
                RecoveryCodes::hash(&RecoveryCodes::normalise(s).unwrap())
            );
        }
        assert_eq!(format!("{:?}", codes[0]), "RecoveryCode([REDACTED])");
    }

    #[test]
    fn normalise_crockford() {
        assert_eq!(
            RecoveryCodes::normalise("abcd-efgh 0123 oilO").unwrap(),
            "ABCDEFGH01230110"
        );
        assert!(
            RecoveryCodes::normalise("ABCDEFGH-0123456").is_err(),
            "15 chars"
        );
        assert!(
            RecoveryCodes::normalise("ABCDEFGH-0123456U").is_err(),
            "U is not in the alphabet"
        );
        assert!(RecoveryCodes::normalise("ABCDEFGH-0123456É").is_err());
    }
}
