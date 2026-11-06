//! `BlobKey`: a validated object key.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize};

use crate::{BlobError, Result};

/// Longest accepted key, in bytes (the S3 limit).
pub const MAX_KEY_BYTES: usize = 1024;

/// A validated object key: non-empty, ≤ 1024 bytes, no NUL, no `..` segment, no empty segment,
/// no leading or trailing `/`.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct BlobKey(String);

impl BlobKey {
    /// Validate `key`.
    ///
    /// # Errors
    /// [`BlobError::InvalidKey`] naming the violated rule.
    pub fn new(key: impl Into<String>) -> Result<Self> {
        let key = key.into();
        validate(&key, false)?;
        Ok(Self(key))
    }

    /// Validate a listing / bulk-delete prefix: same rules, but it may be empty or end with `/`.
    ///
    /// # Errors
    /// [`BlobError::InvalidKey`] naming the violated rule.
    pub fn validate_prefix(prefix: &str) -> Result<()> {
        validate(prefix, true)
    }

    /// The key as a string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Unwrap into the string.
    #[must_use]
    pub fn into_string(self) -> String {
        self.0
    }

    /// Path segments between `/`.
    pub fn segments(&self) -> impl Iterator<Item = &str> {
        self.0.split('/')
    }

    /// Last segment.
    #[must_use]
    pub fn file_name(&self) -> &str {
        self.0.rsplit('/').next().unwrap_or(&self.0)
    }

    /// `prefix` + this key; `prefix` must already be validated with [`BlobKey::validate_prefix`]
    /// and end in `/` (or be empty).
    ///
    /// # Errors
    /// [`BlobError::InvalidKey`] when the result exceeds the length limit.
    pub fn prefixed(&self, prefix: &str) -> Result<Self> {
        Self::new(format!("{prefix}{}", self.0))
    }

    /// This key without `prefix`, or `None` if it does not start with it.
    #[must_use]
    pub fn strip_prefix(&self, prefix: &str) -> Option<Self> {
        self.0
            .strip_prefix(prefix)
            .filter(|rest| !rest.is_empty())
            .map(|rest| Self(rest.to_owned()))
    }
}

fn validate(key: &str, prefix: bool) -> Result<()> {
    if key.is_empty() {
        return if prefix {
            Ok(())
        } else {
            Err(BlobError::invalid_key("empty"))
        };
    }
    if key.len() > MAX_KEY_BYTES {
        return Err(BlobError::invalid_key(format!(
            "longer than {MAX_KEY_BYTES} bytes"
        )));
    }
    if key.bytes().any(|b| b == 0) {
        return Err(BlobError::invalid_key("contains NUL"));
    }
    if key.starts_with('/') {
        return Err(BlobError::invalid_key("leading '/'"));
    }
    if key.ends_with('/') && !prefix {
        return Err(BlobError::invalid_key("trailing '/'"));
    }
    let body = if prefix {
        key.strip_suffix('/').unwrap_or(key)
    } else {
        key
    };
    for segment in body.split('/') {
        if segment.is_empty() {
            return Err(BlobError::invalid_key("empty segment"));
        }
        if segment == ".." {
            return Err(BlobError::invalid_key("'..' segment"));
        }
    }
    Ok(())
}

impl fmt::Debug for BlobKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BlobKey({:?})", self.0)
    }
}

impl fmt::Display for BlobKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for BlobKey {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl std::str::FromStr for BlobKey {
    type Err = BlobError;
    fn from_str(s: &str) -> Result<Self> {
        Self::new(s)
    }
}

impl TryFrom<String> for BlobKey {
    type Error = BlobError;
    fn try_from(s: String) -> Result<Self> {
        Self::new(s)
    }
}

impl TryFrom<&str> for BlobKey {
    type Error = BlobError;
    fn try_from(s: &str) -> Result<Self> {
        Self::new(s)
    }
}

impl<'de> Deserialize<'de> for BlobKey {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Self::new(s).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reason(k: &str) -> String {
        match BlobKey::new(k) {
            Err(BlobError::InvalidKey(r)) => r,
            other => panic!("{k:?}: expected InvalidKey, got {other:?}"),
        }
    }

    #[test]
    fn accepts_ordinary_keys() {
        for k in [
            "a",
            "a/b/c.txt",
            "uploads/2026/01/file name with spaces.png",
            ".hidden",
            "a/./b",
            "ünïcödé/ключ",
        ] {
            assert!(BlobKey::new(k).is_ok(), "{k}");
        }
        assert!(BlobKey::new("x".repeat(MAX_KEY_BYTES)).is_ok());
    }

    #[test]
    fn rejects_each_rule() {
        assert_eq!(reason(""), "empty");
        assert_eq!(
            reason(&"x".repeat(MAX_KEY_BYTES + 1)),
            "longer than 1024 bytes"
        );
        assert_eq!(reason("a\0b"), "contains NUL");
        assert_eq!(reason("/etc/passwd"), "leading '/'");
        assert_eq!(reason("a/"), "trailing '/'");
        assert_eq!(reason("a//b"), "empty segment");
        assert_eq!(reason("../x"), "'..' segment");
        assert_eq!(reason("a/../../x"), "'..' segment");
        assert_eq!(reason(".."), "'..' segment");
    }

    #[test]
    fn prefix_rules_relax_empty_and_trailing_slash() {
        assert!(BlobKey::validate_prefix("").is_ok());
        assert!(BlobKey::validate_prefix("a/").is_ok());
        assert!(BlobKey::validate_prefix("a/b").is_ok());
        assert!(BlobKey::validate_prefix("/a").is_err());
        assert!(BlobKey::validate_prefix("a//").is_err());
        assert!(BlobKey::validate_prefix("a/../").is_err());
    }

    #[test]
    fn prefixed_and_strip_roundtrip() {
        let k = BlobKey::new("x/y").unwrap();
        let p = k.prefixed("tenant-1/").unwrap();
        assert_eq!(p.as_str(), "tenant-1/x/y");
        assert_eq!(p.strip_prefix("tenant-1/").unwrap(), k);
        assert!(p.strip_prefix("other/").is_none());
        assert!(
            k.strip_prefix("x/y").is_none(),
            "stripping everything is not a key"
        );
        assert_eq!(k.file_name(), "y");
    }

    #[test]
    fn serde_validates() {
        let k: BlobKey = serde_json::from_str("\"a/b\"").unwrap();
        assert_eq!(k.as_str(), "a/b");
        assert!(serde_json::from_str::<BlobKey>("\"/a\"").is_err());
        assert_eq!(serde_json::to_string(&k).unwrap(), "\"a/b\"");
    }
}
