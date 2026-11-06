//! The `mbr-mcp-install` binary against `*_CONFIG_PATH` tempfiles.
#![cfg(feature = "cli")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{fs, path::Path, process::Command};

fn bin(home: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_mbr-mcp-install"));
    // Point every target somewhere harmless so a bug can never reach the real home directory.
    cmd.env("HOME", home)
        .env("CLAUDE_CONFIG_PATH", home.join("claude.json"))
        .env("GEMINI_CONFIG_PATH", home.join("gemini/settings.json"))
        .env("COPILOT_CONFIG_PATH", home.join("copilot/mcp.json"));
    cmd
}

#[test]
fn add_then_remove() {
    let home = tempfile::tempdir().unwrap();
    let out = bin(home.path())
        .args([
            "add",
            "x",
            "--command",
            "x-mcp",
            "--targets",
            "claude",
            "--targets",
            "gemini",
        ])
        .args(["--args", "--read-only", "--env", "A=1"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("claude: added x"), "{stdout}");
    assert!(stdout.contains("gemini: added x"), "{stdout}");

    let want = "{\n  \"mcpServers\": {\n    \"x\": {\n      \"command\": \"x-mcp\",\n      \"args\": [\n        \"--read-only\"\n      ],\n      \"env\": {\n        \"A\": \"1\"\n      }\n    }\n  }\n}\n";
    assert_eq!(
        fs::read_to_string(home.path().join("claude.json")).unwrap(),
        want
    );
    assert_eq!(
        fs::read_to_string(home.path().join("gemini/settings.json")).unwrap(),
        want
    );
    assert!(!home.path().join("copilot").exists());

    let again = bin(home.path())
        .args(["add", "x", "--command", "x-mcp", "--targets", "claude"])
        .args(["--args", "--read-only", "--env", "A=1"])
        .output()
        .unwrap();
    assert!(again.status.success());
    assert!(String::from_utf8_lossy(&again.stdout).contains("claude: unchanged x"));

    let out = bin(home.path())
        .args(["remove", "x", "--targets", "claude"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("claude: removed x"));
    assert_eq!(
        fs::read_to_string(home.path().join("claude.json")).unwrap(),
        "{\n  \"mcpServers\": {}\n}\n"
    );
    assert_eq!(
        fs::read_to_string(home.path().join("gemini/settings.json")).unwrap(),
        want
    );
}

#[test]
fn targets_default_to_claude() {
    let home = tempfile::tempdir().unwrap();
    let out = bin(home.path())
        .args(["add", "x", "--command", "x-mcp"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(home.path().join("claude.json").exists());
    assert!(!home.path().join("gemini").exists());
}

#[test]
fn invalid_config_exits_1_and_leaves_the_file() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("claude.json");
    fs::write(&path, "not json").unwrap();
    let out = bin(home.path())
        .args(["add", "x", "--command", "x-mcp"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("is not a valid MCP config"), "{stderr}");
    assert_eq!(fs::read_to_string(&path).unwrap(), "not json");
}

#[test]
fn malformed_env_pair_is_a_usage_error() {
    let home = tempfile::tempdir().unwrap();
    let out = bin(home.path())
        .args(["add", "x", "--command", "x-mcp", "--env", "NOEQUALS"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(!home.path().join("claude.json").exists());
}
