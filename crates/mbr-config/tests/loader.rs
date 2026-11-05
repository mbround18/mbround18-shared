//! Contract tests for `contracts/loader.md`. The lookup is always a `HashMap`; TOML files are
//! written to a tempdir because figment reads files itself.
#![cfg(feature = "figment")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::path::Path;

use mbr_config::types::ListenConfig;
use mbr_config::{ConfigError, Loader, Validate};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields, default)]
struct Settings {
    listen: ListenConfig,
    drain_timeout_secs: u64,
    name: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            listen: ListenConfig::default(),
            drain_timeout_secs: 10,
            name: String::new(),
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

#[derive(Serialize)]
struct FakeCli {
    listen: FakeListen,
    name: Option<String>,
}

#[derive(Serialize)]
struct FakeListen {
    port: Option<u16>,
}

fn map(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

fn write(dir: &Path, name: &str, contents: &str) -> std::path::PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, contents).unwrap();
    path
}

#[test]
fn precedence_defaults_file_env_cli() {
    let dir = tempfile::tempdir().unwrap();
    let file = write(dir.path(), "config.toml", "[listen]\nport = 9000\n");
    let env = map(&[("APP_LISTEN__PORT", "9001")]);
    let cli = FakeCli {
        listen: FakeListen { port: Some(9002) },
        name: None,
    };

    let s: Settings = Loader::new("APP")
        .lookup(env.clone())
        .file(&file)
        .env()
        .cli(&cli)
        .load()
        .unwrap();
    assert_eq!(s.listen.addr.port(), 9002);

    let s: Settings = Loader::new("APP")
        .lookup(env)
        .file(&file)
        .env()
        .load()
        .unwrap();
    assert_eq!(s.listen.addr.port(), 9001);

    let s: Settings = Loader::new("APP")
        .lookup(map(&[]))
        .file(&file)
        .env()
        .load()
        .unwrap();
    assert_eq!(s.listen.addr.port(), 9000);

    let s: Settings = Loader::new("APP").lookup(map(&[])).env().load().unwrap();
    assert_eq!(s.listen.addr.port(), 8080);
    assert_eq!(s.listen.addr.ip().to_string(), "0.0.0.0");
    assert_eq!(s.drain_timeout_secs, 10);
}

#[test]
fn unknown_key_names_key_and_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = write(dir.path(), "bad.toml", "nope = 1\n");
    let err = Loader::new("APP")
        .lookup(map(&[]))
        .file(&file)
        .load::<Settings>()
        .unwrap_err();
    assert_eq!(err.code(), "parse");
    let text = err.to_string();
    assert!(text.contains("nope"), "{text}");
    assert!(text.contains("bad.toml"), "{text}");
}

#[test]
fn required_file_missing_is_parse_naming_path() {
    let err = Loader::new("APP")
        .lookup(map(&[]))
        .file("does-not-exist.toml")
        .load::<Settings>()
        .unwrap_err();
    assert!(matches!(err, ConfigError::Parse { .. }));
    assert!(err.to_string().contains("does-not-exist.toml"), "{err}");
}

#[test]
fn optional_file_missing_is_skipped() {
    let s: Settings = Loader::new("APP")
        .lookup(map(&[]))
        .file_opt("does-not-exist.toml")
        .load()
        .unwrap();
    assert_eq!(s, Settings::default());
}

#[test]
fn prefix_config_env_names_optional_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = write(dir.path(), "from-env.toml", "name = \"from-env\"\n");
    let env = map(&[("APP_CONFIG", file.to_str().unwrap())]);
    let s: Settings = Loader::new("APP").lookup(env).env().load().unwrap();
    assert_eq!(s.name, "from-env");
}

#[test]
fn validate_error_is_returned_verbatim() {
    let dir = tempfile::tempdir().unwrap();
    let file = write(dir.path(), "zero.toml", "drain_timeout_secs = 0\n");
    let err = Loader::new("APP")
        .lookup(map(&[]))
        .file(&file)
        .load::<Settings>()
        .unwrap_err();
    match err {
        ConfigError::Invalid { field, .. } => assert_eq!(field, "drain_timeout_secs"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn cli_none_does_not_clear_file_value() {
    let dir = tempfile::tempdir().unwrap();
    let file = write(dir.path(), "named.toml", "name = \"from-file\"\n");
    let cli = FakeCli {
        listen: FakeListen { port: None },
        name: None,
    };
    let s: Settings = Loader::new("APP")
        .lookup(map(&[]))
        .file(&file)
        .cli(&cli)
        .load()
        .unwrap();
    assert_eq!(s.name, "from-file");
    assert_eq!(s.listen.addr.port(), 8080);
}

#[test]
fn env_layer_coerces_numbers_and_nested_keys() {
    let env = map(&[
        ("APP_LISTEN__PORT", "7000"),
        ("APP_LISTEN__HOST", "127.0.0.1"),
        ("OTHER_NAME", "x"),
    ]);
    let s: Settings = Loader::new("APP").lookup(env).env().load().unwrap();
    assert_eq!(s.listen.addr.to_string(), "127.0.0.1:7000");
    assert_eq!(s.name, "");
}

#[test]
fn prefix_is_normalised() {
    assert_eq!(Loader::new("app").prefix(), "APP_");
    assert_eq!(Loader::new("APP_").prefix(), "APP_");
    assert_eq!(Loader::new("App__").prefix(), "APP_");
}

#[test]
fn env_config_pointing_at_missing_file_is_an_error() {
    let env = map(&[("APP_CONFIG", "/definitely/not/here.toml")]);
    let err = Loader::new("APP")
        .lookup(env)
        .env()
        .load::<Settings>()
        .unwrap_err();
    assert!(matches!(err, ConfigError::Parse { .. }), "{err:?}");
    assert!(err.to_string().contains("not found"), "{err}");
}
