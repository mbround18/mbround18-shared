//! `mcp install` / `mcp uninstall` through `register`, against a temp HOME.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../examples/support/fixture_cli.rs"]
mod fixture_cli;

use std::collections::HashMap;
use std::path::Path;

use mbr_mcp_clap::{InstallArgs, register};
use mbr_mcp_install::Target;
use serde_json::{Value, json};

#[test]
fn install_writes_serve_under_the_mcp_path_and_uninstall_removes_it() {
    let home = tempfile::tempdir().unwrap();
    let lookup = HashMap::from([(
        "HOME".to_owned(),
        home.path().to_string_lossy().into_owned(),
    )]);
    let bridge = fixture_cli::bridge().unwrap();
    let args = InstallArgs {
        target: vec![Target::Claude],
        name: None,
    };
    let exe = Path::new("/opt/bin/fixture-cli");
    let config = home.path().join(".claude.json");

    let mut out = Vec::new();
    register(&bridge, &args, exe, &lookup, &mut out, true).unwrap();
    assert_eq!(
        String::from_utf8(out).unwrap(),
        format!("claude: added fixture-cli ({})\n", config.display())
    );
    let written: Value = serde_json::from_str(&std::fs::read_to_string(&config).unwrap()).unwrap();
    assert_eq!(
        written["mcpServers"]["fixture-cli"],
        json!({"command": "/opt/bin/fixture-cli", "args": ["mcp", "serve"], "env": {}})
    );

    let mut out = Vec::new();
    register(&bridge, &args, exe, &lookup, &mut out, true).unwrap();
    assert!(
        String::from_utf8(out)
            .unwrap()
            .starts_with("claude: unchanged")
    );

    let mut out = Vec::new();
    register(&bridge, &args, exe, &lookup, &mut out, false).unwrap();
    assert!(
        String::from_utf8(out)
            .unwrap()
            .starts_with("claude: removed fixture-cli")
    );
}

#[test]
fn mcp_args_parse_with_defaults() {
    use clap::Parser as _;
    let cli = fixture_cli::Cli::try_parse_from(["fixture-cli", "mcp", "install", "--name", "fx"])
        .unwrap();
    assert_eq!(
        cli.cmd,
        fixture_cli::Cmd::Mcp(mbr_mcp_clap::McpArgs::Install(InstallArgs {
            target: vec![Target::Claude],
            name: Some("fx".into()),
        }))
    );
}
