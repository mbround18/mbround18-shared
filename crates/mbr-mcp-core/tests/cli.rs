//! Contract `bootstrap.md` "`CommonCli` / `common_cli!`".
//!
//! Environment cases re-execute this test binary with the variables set (the edition-2024
//! `set_var` is `unsafe`, which the workspace forbids); the child runs one named test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::process::Command;

use clap::{CommandFactory, Parser};
use mbr_mcp_core::{CommonArgs, CommonCli, ServerDefaults};

mbr_mcp_core::common_cli!(prefix = "EXAMPLE_MCP", name = ExampleCli);

#[derive(Parser, Debug)]
struct Cli {
    #[command(flatten)]
    common: CommonCli,
}

#[derive(Parser, Debug)]
struct Example {
    #[command(flatten)]
    common: ExampleCli,
}

const CHILD: &str = "MBR_CLI_TEST_CHILD";

/// In the parent: re-runs `test` with `env` and asserts it passed. In the child: returns
/// `true` so the test body runs its assertions.
fn in_child(test: &str, env: &[(&str, &str)]) -> bool {
    if std::env::var(CHILD).is_ok() {
        return true;
    }
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args(["--exact", test, "--test-threads=1"])
        .env(CHILD, "1");
    for key in [
        "MCP_LOG",
        "MCP_MAX_BYTES",
        "MCP_READ_ONLY",
        "EXAMPLE_MCP_LOG",
        "EXAMPLE_MCP_MAX_BYTES",
        "EXAMPLE_MCP_READ_ONLY",
    ] {
        cmd.env_remove(key);
    }
    let status = cmd.envs(env.iter().copied()).status().unwrap();
    assert!(status.success(), "child run of {test} with {env:?} failed");
    false
}

#[test]
fn defaults_without_flags_or_env() {
    if !in_child("defaults_without_flags_or_env", &[]) {
        return;
    }
    let cli = Cli::try_parse_from(["srv"]).unwrap();
    assert_eq!(cli.common.log(), "info");
    assert_eq!(cli.common.max_bytes(), None);
    assert!(!cli.common.read_only());
}

#[test]
fn flags_parse() {
    if !in_child("flags_parse", &[]) {
        return;
    }
    let cli = Cli::try_parse_from([
        "srv",
        "--log",
        "debug",
        "--max-bytes",
        "1000",
        "--read-only",
    ])
    .unwrap();
    assert_eq!(cli.common.log(), "debug");
    assert_eq!(cli.common.max_bytes(), Some(1000));
    assert!(cli.common.read_only());
}

#[test]
fn env_sets_every_flag() {
    if !in_child(
        "env_sets_every_flag",
        &[
            ("MCP_LOG", "warn"),
            ("MCP_MAX_BYTES", "77"),
            ("MCP_READ_ONLY", "true"),
        ],
    ) {
        return;
    }
    let cli = Cli::try_parse_from(["srv"]).unwrap();
    assert_eq!(cli.common.log(), "warn");
    assert_eq!(cli.common.max_bytes(), Some(77));
    assert!(cli.common.read_only());
}

#[test]
fn read_only_env_accepts_one() {
    if in_child("read_only_env_accepts_one", &[("MCP_READ_ONLY", "1")]) {
        assert!(Cli::try_parse_from(["srv"]).unwrap().common.read_only());
    }
}

#[test]
fn read_only_env_accepts_false() {
    if in_child("read_only_env_accepts_false", &[("MCP_READ_ONLY", "false")]) {
        assert!(!Cli::try_parse_from(["srv"]).unwrap().common.read_only());
    }
}

#[test]
fn read_only_env_accepts_zero() {
    if in_child("read_only_env_accepts_zero", &[("MCP_READ_ONLY", "0")]) {
        assert!(!Cli::try_parse_from(["srv"]).unwrap().common.read_only());
    }
}

#[test]
fn macro_prefix_reads_its_own_env() {
    if !in_child(
        "macro_prefix_reads_its_own_env",
        &[("EXAMPLE_MCP_LOG", "debug"), ("MCP_LOG", "error")],
    ) {
        return;
    }
    assert_eq!(
        Example::try_parse_from(["srv"]).unwrap().common.log(),
        "debug"
    );
    assert_eq!(Cli::try_parse_from(["srv"]).unwrap().common.log(), "error");
}

#[test]
fn help_lists_flags_with_env_names_under_mcp() {
    for (help, prefix) in [
        (Cli::command().render_help().to_string(), "MCP"),
        (Example::command().render_help().to_string(), "EXAMPLE_MCP"),
    ] {
        assert!(help.contains("MCP:"), "{help}");
        for (flag, env) in [
            ("--log", "_LOG"),
            ("--max-bytes", "_MAX_BYTES"),
            ("--read-only", "_READ_ONLY"),
        ] {
            assert!(help.contains(flag), "{flag} missing:\n{help}");
            assert!(
                help.contains(&format!("env: {prefix}{env}")),
                "{prefix}{env} missing:\n{help}"
            );
        }
    }
}

#[test]
fn max_bytes_or_defaults_and_clamps() {
    if !in_child("max_bytes_or_defaults_and_clamps", &[]) {
        return;
    }
    let defaults = ServerDefaults::new(40_000);
    let none = Cli::try_parse_from(["srv"]).unwrap();
    assert_eq!(none.common.max_bytes_or(defaults), 40_000);
    let big = Cli::try_parse_from(["srv", "--max-bytes", "500000"]).unwrap();
    assert_eq!(big.common.max_bytes_or(defaults), 400_000);
}
