//! `check-config` body: redacted TOML on success, `ConfigError` on failure.
#![cfg(feature = "figment")]
#![allow(clippy::unwrap_used)]

use std::collections::HashMap;

use mbr_config::{ConfigError, Loader, Validate, check_config};
use secrecy::SecretString;
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize)]
#[serde(default)]
struct Settings {
    #[serde(serialize_with = "mbr_config::redact::secret")]
    api_key: SecretString,
    drain_timeout_secs: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            api_key: SecretString::from(String::new()),
            drain_timeout_secs: 10,
        }
    }
}

impl Validate for Settings {
    fn validate(&self) -> Result<(), ConfigError> {
        if self.drain_timeout_secs == 0 {
            return Err(ConfigError::invalid("drain_timeout_secs", "must be > 0"));
        }
        Ok(())
    }
}

fn env() -> HashMap<String, String> {
    HashMap::from([("APP_API_KEY".to_owned(), "topsecret".to_owned())])
}

#[test]
fn good_config_renders_redacted() {
    let loader = Loader::new("APP")
        .lookup(env())
        .file("tests/fixtures/good.toml")
        .env();
    let toml = check_config::check::<Settings, _>(loader).unwrap();
    assert!(toml.contains("api_key = \"[REDACTED]\""), "{toml}");
    assert!(toml.contains("drain_timeout_secs = 10"), "{toml}");
    assert!(!toml.contains("topsecret"), "{toml}");
}

#[test]
fn bad_config_is_an_error() {
    let loader = Loader::new("APP")
        .lookup(env())
        .file("tests/fixtures/bad.toml")
        .env();
    let err = check_config::check::<Settings, _>(loader).unwrap_err();
    assert!(
        matches!(err, ConfigError::Parse { .. } | ConfigError::Invalid { .. }),
        "{err:?}"
    );
}
