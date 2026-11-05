//! Process-level contract: `check-config` exits 0 with redacted TOML, or 2 with `error:`.
#![allow(clippy::unwrap_used)]

use std::process::Command;

fn run(fixture: &str) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_example-service"))
        .arg("check-config")
        .env_clear()
        .env("APP_CONFIG", format!("tests/fixtures/{fixture}"))
        .output()
        .unwrap()
}

#[test]
fn good_config_exits_zero() {
    let out = run("good.toml");
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(
        out.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("port = 9000"), "{stdout}");
    assert!(stdout.contains("drain_timeout_secs = 15"), "{stdout}");
}

#[test]
fn bad_config_exits_two() {
    let out = run("bad.toml");
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.starts_with("error:"), "{stderr}");
    assert!(stderr.contains("drain_timeout_secs"), "{stderr}");
}

#[test]
fn missing_config_file_exits_two() {
    let out = run("nope.toml");
    assert_eq!(out.status.code(), Some(2));
}
