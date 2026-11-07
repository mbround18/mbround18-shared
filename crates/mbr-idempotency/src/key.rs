//! [`IdempotencyKey`] and [`RecordKey`].

use std::fmt;
use std::str::FromStr;

use crate::error::IdempotencyError;

/// Longest accepted key, in bytes.
pub const MAX_KEY_LEN: usize = 255;

/// A validated `Idempotency-Key`: 1–255 bytes of visible ASCII (`0x21..=0x7E`).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct IdempotencyKey(String);

impl IdempotencyKey {
    /// Validate `key`.
    ///
    /// # Errors
    /// [`IdempotencyError::InvalidKey`] when `key` is empty, longer than 255 bytes, or has a
    /// byte outside `0x21..=0x7E`.
    pub fn parse(key: &str) -> Result<Self, IdempotencyError> {
        Self::from_bytes(key.as_bytes())
    }

    /// Validate raw header bytes.
    ///
    /// # Errors
    /// As [`IdempotencyKey::parse`].
    pub fn from_bytes(key: &[u8]) -> Result<Self, IdempotencyError> {
        if key.is_empty()
            || key.len() > MAX_KEY_LEN
            || !key.iter().all(|b| (0x21..=0x7E).contains(b))
        {
            return Err(IdempotencyError::InvalidKey);
        }
        String::from_utf8(key.to_vec())
            .map(Self)
            .map_err(|_| IdempotencyError::InvalidKey)
    }

    /// The key text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for IdempotencyKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for IdempotencyKey {
    type Err = IdempotencyError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl TryFrom<&str> for IdempotencyKey {
    type Error = IdempotencyError;

    fn try_from(s: &str) -> Result<Self, Self::Error> {
        Self::parse(s)
    }
}

impl AsRef<str> for IdempotencyKey {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

/// Where a record lives: keys are scoped per principal, so two callers never share one.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RecordKey {
    /// The caller's stable id (`CurrentPrincipal` id with feature `auth`, else `anonymous`).
    pub principal: String,
    /// The client's key.
    pub key: IdempotencyKey,
}

impl RecordKey {
    /// A record key for `principal` and `key`.
    #[must_use]
    pub fn new(principal: impl Into<String>, key: IdempotencyKey) -> Self {
        Self {
            principal: principal.into(),
            key,
        }
    }
}
