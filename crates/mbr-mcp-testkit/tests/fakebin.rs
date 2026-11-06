//! Contract `testkit.md` `FakeBin`.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{fs, os::unix::fs::PermissionsExt, process::Command};

use mbr_mcp_testkit::FakeBin;

fn sh(path: &str, cmd: &str) -> std::process::Output {
    Command::new("sh")
        .args(["-c", cmd])
        .env("PATH", path)
        .output()
        .unwrap()
}

#[test]
fn replies_logs_calls_and_rejects_the_unscripted() {
    let fake = FakeBin::new("docker")
        .unwrap()
        .reply_on(&["ps"], "CONTAINER\n", 0)
        .unwrap()
        .reply_stderr(&["pull"], "denied: it's \"private\"\n", 1)
        .unwrap();
    let path = fake.path_env();

    let ps = sh(&path, "docker ps --all");
    assert!(ps.status.success());
    assert_eq!(String::from_utf8(ps.stdout).unwrap(), "CONTAINER\n");

    let pull = sh(&path, "docker pull x");
    assert_eq!(pull.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&pull.stdout), "");
    assert_eq!(
        String::from_utf8(pull.stderr).unwrap(),
        "denied: it's \"private\"\n"
    );

    let rm = sh(&path, "docker rm x");
    assert_eq!(rm.status.code(), Some(127));
    assert_eq!(String::from_utf8(rm.stderr).unwrap(), "unscripted: rm x\n");

    // `psx` is a different word, not a match for `ps`.
    assert_eq!(sh(&path, "docker psx").status.code(), Some(127));

    sh(&path, r#"docker exec web sh -c 'echo "a\b"'"#);
    let calls = fake.calls().unwrap();
    assert_eq!(calls[0], ["ps", "--all"]);
    assert_eq!(calls[1], ["pull", "x"]);
    assert_eq!(calls[2], ["rm", "x"]);
    assert_eq!(calls[4], ["exec", "web", "sh", "-c", r#"echo "a\b""#]);
}

#[test]
fn first_matching_rule_wins() {
    let fake = FakeBin::new("git")
        .unwrap()
        .reply_on(&["status", "--short"], "short\n", 0)
        .unwrap()
        .reply_on(&["status"], "long\n", 0)
        .unwrap();
    let out = sh(&fake.path_env(), "git status --short");
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "short\n");
    let out = sh(&fake.path_env(), "git status");
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "long\n");
}

#[test]
fn shim_resolves_before_a_real_binary_later_on_path() {
    let fake = FakeBin::new("docker")
        .unwrap()
        .reply_on(&[], "fake\n", 0)
        .unwrap();
    let real = tempfile::tempdir().unwrap();
    let real_bin = real.path().join("docker");
    fs::write(&real_bin, "#!/bin/sh\necho real\n").unwrap();
    fs::set_permissions(&real_bin, fs::Permissions::from_mode(0o755)).unwrap();

    let path = format!("{}:{}", fake.path_env(), real.path().display());
    fake.assert_resolves(&path);
    assert_eq!(
        String::from_utf8(sh(&path, "docker").stdout).unwrap(),
        "fake\n"
    );

    let reversed = format!("{}:{}", real.path().display(), fake.dir().display());
    let wrong = std::panic::catch_unwind(|| fake.assert_resolves(&reversed));
    assert!(wrong.is_err());
}
