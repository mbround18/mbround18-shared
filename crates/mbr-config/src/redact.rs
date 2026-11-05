//! Serialize secrets as the literal `"[REDACTED]"`.
//!
//! `SecretString` deliberately does not implement `Serialize`; a settings struct that forgets
//! `#[serde(serialize_with = "mbr_config::redact::secret")]` fails to compile instead of leaking.

use secrecy::SecretString;
use serde::{Serialize, Serializer};

/// The marker written in place of every secret.
pub const REDACTED: &str = "[REDACTED]";

/// `#[serde(serialize_with = "mbr_config::redact::secret")]` for `SecretString` fields.
///
/// # Errors
/// Serializer errors only.
pub fn secret<S: Serializer>(_: &SecretString, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(REDACTED)
}

/// `#[serde(serialize_with = "mbr_config::redact::secret_opt")]` for `Option<SecretString>` fields.
///
/// # Errors
/// Serializer errors only.
pub fn secret_opt<S: Serializer>(v: &Option<SecretString>, s: S) -> Result<S::Ok, S::Error> {
    match v {
        Some(_) => s.serialize_some(REDACTED),
        None => s.serialize_none(),
    }
}

/// Newtype that delegates `Serialize`, documenting that the wrapped value is safe to print.
#[derive(Debug, Clone, Copy)]
pub struct Redacted<'a, T: Serialize>(pub &'a T);

impl<T: Serialize> Serialize for Redacted<'_, T> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(s)
    }
}

/// Render a settings struct as pretty TOML (used by `check-config`).
///
/// # Errors
/// [`crate::ConfigError::Invalid`] when the value cannot be represented as TOML.
#[cfg(feature = "figment")]
pub fn to_toml<T: Serialize>(v: &T) -> crate::Result<String> {
    toml::to_string_pretty(v).map_err(|e| crate::ConfigError::invalid("<settings>", e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Serialize)]
    struct S {
        #[serde(serialize_with = "secret")]
        api_key: SecretString,
        #[serde(serialize_with = "secret_opt")]
        webhook: Option<SecretString>,
        #[serde(serialize_with = "secret_opt")]
        unset: Option<SecretString>,
    }

    #[test]
    fn secrets_serialise_as_marker() {
        let s = S {
            api_key: SecretString::from("topsecret"),
            webhook: Some(SecretString::from("hook")),
            unset: None,
        };
        let json = serde_json::to_string(&Redacted(&s)).unwrap();
        assert_eq!(
            json,
            r#"{"api_key":"[REDACTED]","webhook":"[REDACTED]","unset":null}"#
        );
    }

    #[cfg(feature = "figment")]
    #[test]
    fn to_toml_redacts() {
        let s = S {
            api_key: SecretString::from("topsecret"),
            webhook: None,
            unset: None,
        };
        let text = to_toml(&s).unwrap();
        assert!(text.contains(r#"api_key = "[REDACTED]""#), "{text}");
        assert!(!text.contains("topsecret"));
    }
}
