//! Keys, the salt and digests.

use std::borrow::Cow;
use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use secrecy::{ExposeSecret as _, SecretBox};

use crate::ConfigError;

/// A cache key: stable bytes that identify it.
pub trait CacheKey {
    /// The key's bytes. Equal keys give equal bytes; different keys, different bytes.
    fn key_bytes(&self) -> Cow<'_, [u8]>;
}

impl<T: CacheKey + ?Sized> CacheKey for &T {
    fn key_bytes(&self) -> Cow<'_, [u8]> {
        (**self).key_bytes()
    }
}

impl CacheKey for str {
    fn key_bytes(&self) -> Cow<'_, [u8]> {
        Cow::Borrowed(self.as_bytes())
    }
}

impl CacheKey for String {
    fn key_bytes(&self) -> Cow<'_, [u8]> {
        Cow::Borrowed(self.as_bytes())
    }
}

impl CacheKey for [u8] {
    fn key_bytes(&self) -> Cow<'_, [u8]> {
        Cow::Borrowed(self)
    }
}

impl CacheKey for Vec<u8> {
    fn key_bytes(&self) -> Cow<'_, [u8]> {
        Cow::Borrowed(self)
    }
}

impl<const N: usize> CacheKey for [u8; N] {
    fn key_bytes(&self) -> Cow<'_, [u8]> {
        Cow::Borrowed(self)
    }
}

impl CacheKey for u64 {
    fn key_bytes(&self) -> Cow<'_, [u8]> {
        Cow::Owned(self.to_be_bytes().to_vec())
    }
}

impl CacheKey for i64 {
    fn key_bytes(&self) -> Cow<'_, [u8]> {
        Cow::Owned(self.to_be_bytes().to_vec())
    }
}

#[cfg(feature = "uuid")]
impl CacheKey for uuid::Uuid {
    fn key_bytes(&self) -> Cow<'_, [u8]> {
        Cow::Owned(self.as_bytes().to_vec())
    }
}

/// Each part is length-prefixed, so `("ab", "c")` and `("a", "bc")` differ.
impl<A: CacheKey, B: CacheKey> CacheKey for (A, B) {
    fn key_bytes(&self) -> Cow<'_, [u8]> {
        let (a, b) = (self.0.key_bytes(), self.1.key_bytes());
        let mut out = Vec::with_capacity(16 + a.len() + b.len());
        for part in [&a, &b] {
            out.extend_from_slice(&u64::try_from(part.len()).unwrap_or(u64::MAX).to_be_bytes());
            out.extend_from_slice(part);
        }
        Cow::Owned(out)
    }
}

/// The key for salted digests. Every replica of a cache must use the same salt.
pub struct Salt(SecretBox<[u8; 32]>);

impl std::fmt::Debug for Salt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Salt(..)")
    }
}

impl Salt {
    /// From 32 raw bytes.
    #[must_use]
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(SecretBox::new(Box::new(bytes)))
    }

    /// From standard base64 of 32 bytes (surrounding whitespace ignored).
    ///
    /// # Errors
    /// [`ConfigError::Salt`] when it doesn't decode to 32 bytes.
    pub fn from_base64(text: &str) -> Result<Self, ConfigError> {
        let bytes = STANDARD
            .decode(text.trim())
            .map_err(|_| ConfigError::Salt("not standard base64".to_owned()))?;
        let bytes: [u8; 32] = bytes
            .try_into()
            .map_err(|_| ConfigError::Salt("must be 32 bytes".to_owned()))?;
        Ok(Self::from_bytes(bytes))
    }

    /// From the environment variable `var`, in base64.
    ///
    /// # Errors
    /// [`ConfigError::Salt`] when it is unset or invalid.
    pub fn from_env(var: &str) -> Result<Self, ConfigError> {
        let text = std::env::var(var).map_err(|_| ConfigError::Salt(format!("{var} is unset")))?;
        Self::from_base64(&text)
    }

    /// From a file (a mounted secret), in base64.
    ///
    /// # Errors
    /// [`ConfigError::Salt`] when it can't be read or is invalid.
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self, ConfigError> {
        let text = std::fs::read_to_string(path.as_ref())
            .map_err(|e| ConfigError::Salt(format!("reading the salt file: {}", e.kind())))?;
        Self::from_base64(&text)
    }

    fn bytes(&self) -> &[u8; 32] {
        self.0.expose_secret()
    }
}

/// The first 16 bytes of a key's BLAKE3 hash: keyed with the salt when there is one. The wire
/// carries these, never keys.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Digest(pub(crate) [u8; 16]);

impl std::fmt::Debug for Digest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Digest(..)")
    }
}

impl Digest {
    pub(crate) fn of(salt: Option<&Salt>, bytes: &[u8]) -> Self {
        let hash = salt.map_or_else(
            || blake3::hash(bytes),
            |salt| blake3::keyed_hash(salt.bytes(), bytes),
        );
        let mut out = [0; 16];
        out.copy_from_slice(&hash.as_bytes()[..16]);
        Self(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digests_are_stable_and_depend_on_the_salt() {
        let a = Salt::from_bytes([1; 32]);
        let b = Salt::from_bytes([2; 32]);
        assert_eq!(Digest::of(Some(&a), b"k"), Digest::of(Some(&a), b"k"));
        assert_ne!(Digest::of(Some(&a), b"k"), Digest::of(Some(&b), b"k"));
        assert_ne!(Digest::of(Some(&a), b"k"), Digest::of(None, b"k"));
        assert_ne!(Digest::of(Some(&a), b"k"), Digest::of(Some(&a), b"l"));
    }

    #[test]
    fn tuple_parts_are_separated() {
        assert_ne!(("ab", "c").key_bytes(), ("a", "bc").key_bytes());
        assert_eq!(("a", 1u64).key_bytes(), ("a", 1u64).key_bytes());
    }

    #[test]
    fn secrets_are_not_printed() {
        assert_eq!(format!("{:?}", Salt::from_bytes([7; 32])), "Salt(..)");
        assert_eq!(format!("{:?}", Digest::of(None, b"k")), "Digest(..)");
    }

    #[test]
    fn base64_salts_must_be_32_bytes() {
        assert!(Salt::from_base64(&STANDARD.encode([9u8; 32])).is_ok());
        assert!(Salt::from_base64(&STANDARD.encode([9u8; 31])).is_err());
        assert!(Salt::from_base64("not base64!").is_err());
    }
}
