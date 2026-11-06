//! `mbr doctor`: JSON rows, `--strict` exit 3, `MBR_RUST_MAX_BEHIND` (contract `mbr-cli.md`).
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::process::Output;

use mbr_mcp_testkit::FakeBin;
use serde_json::Value;

/// `mbr doctor --offline <args>` with only fake `rustc` and `cargo` 1.95 (4 releases behind the embedded
/// snapshot's 1.99) and `bash` (its interpreter) on `PATH`, so no real tool is detected.
fn doctor(args: &[&str], env: &[(&str, &str)]) -> Output {
    let rustc = FakeBin::new("rustc")
        .unwrap()
        .reply_on(&["--version"], "rustc 1.95.0 (aaaaaaaaa 2026-04-16)", 0)
        .unwrap();
    let cargo = FakeBin::new("cargo")
        .unwrap()
        .reply_on(&["--version"], "cargo 1.95.0 (bbbbbbbbb 2026-04-01)", 0)
        .unwrap();
    let home = tempfile::tempdir().unwrap();
    let shims = home.path().join("shims");
    std::fs::create_dir(&shims).unwrap();
    let bash = ["/usr/bin/bash", "/bin/bash"]
        .into_iter()
        .find(|p| std::path::Path::new(p).exists())
        .unwrap();
    std::os::unix::fs::symlink(bash, shims.join("bash")).unwrap();
    let path = std::env::join_paths([rustc.dir(), cargo.dir(), shims.as_path()]).unwrap();
    std::process::Command::new(env!("CARGO_BIN_EXE_mbr"))
        .arg("doctor")
        .arg("--offline")
        .args(args)
        .env_clear()
        .env("PATH", path)
        .env("HOME", home.path())
        .env("XDG_CACHE_HOME", home.path().join("cache"))
        .envs(env.iter().copied())
        .output()
        .unwrap()
}

#[test]
fn json_rows_have_the_contract_fields() {
    let out = doctor(&["--json"], &[]);
    assert!(out.status.success());
    let rows: Vec<Value> = serde_json::from_slice(&out.stdout).unwrap();
    let rustc = rows.iter().find(|r| r["tool"] == "rustc").unwrap();
    assert_eq!(rustc["version"], "1.95.0");
    assert_eq!(rustc["status"], "behind");
    assert!(
        rustc["message"]
            .as_str()
            .unwrap()
            .contains("4 releases behind"),
        "{rustc}"
    );
    assert!(
        rustc["source"]
            .as_str()
            .unwrap()
            .starts_with("embedded snapshot"),
        "{rustc}"
    );
    let node = rows.iter().find(|r| r["tool"] == "node").unwrap();
    assert_eq!(node["status"], "missing");
    for row in &rows {
        let mut keys: Vec<&str> = row
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, ["message", "source", "status", "tool", "version"]);
    }
}

#[test]
fn strict_exits_3_on_a_warning() {
    assert_eq!(doctor(&["--strict"], &[]).status.code(), Some(3));
}

#[test]
fn rust_max_behind_from_the_environment() {
    let out = doctor(&["--strict"], &[("MBR_RUST_MAX_BEHIND", "5")]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
}
