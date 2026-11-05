//! `StartError` / `Exit` contract (exit-code behaviour of `report()` is covered by the
//! example-service process test).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io;
use std::process::ExitCode;

use mbr_config::{ConfigError, Exit, StartError, StartResult};

#[test]
fn exit_codes_and_kinds() {
    let config = StartError::Config(ConfigError::invalid("a", "b"));
    assert_eq!(config.exit_code(), 2);
    assert_eq!(config.code(), "config");
    let dep = StartError::dependency("oidc", io::Error::other("x"));
    assert_eq!(dep.exit_code(), 3);
    assert_eq!(dep.code(), "dependency");
    assert!(dep.to_string().contains("oidc"), "{dep}");
    let other = StartError::other(io::Error::other("x"));
    assert_eq!(other.exit_code(), 1);
    assert_eq!(other.code(), "other");
}

#[test]
fn question_mark_converts_config_error() {
    fn run() -> StartResult {
        Err(ConfigError::Missing { name: "X".into() })?;
        Ok(())
    }
    let err = run().unwrap_err();
    assert!(matches!(
        err,
        StartError::Config(ConfigError::Missing { .. })
    ));
    assert!(err.to_string().contains('X'));
}

#[test]
fn exit_constructors() {
    let _ok = Exit::ok();
    let _from_err: Exit = Err::<(), _>(StartError::other(io::Error::other("x"))).into();
    let _from_code = Exit::from_code(ExitCode::from(2));
    let _from_start_error: Exit = StartError::other(io::Error::other("x")).into();
}
