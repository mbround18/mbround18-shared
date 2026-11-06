//! JSON arguments to argv, and argv back through clap.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../examples/support/fixture_cli.rs"]
mod fixture_cli;

use std::path::PathBuf;

use fixture_cli::{Cli, Cmd, DbCmd, DeployArgs, Env};
use mbr_mcp_clap::{JsonObject, argv_for, parse_without_env, render_clap_error};
use serde_json::{Value, json};

fn to_argv(tool: &str, args: Value) -> mbr_mcp_clap::Result<Vec<String>> {
    let bridge = fixture_cli::bridge().unwrap();
    let Value::Object(args) = args else {
        panic!("args must be an object")
    };
    argv_for(bridge.tool(tool).unwrap(), &args)
}

#[test]
fn every_kind_lands_where_clap_expects_it() {
    let argv = to_argv(
        "deploy",
        json!({
            "verbose": true, "env": "prod", "tag": ["a", "b"], "q": 2, "color": false,
            "timeout": 1.5, "level": -3, "extra": ["--x", "y"],
        }),
    )
    .unwrap();
    assert_eq!(
        argv,
        [
            "fixture-cli",
            "--verbose",
            "deploy",
            "--tag",
            "a",
            "--tag",
            "b",
            "-q",
            "-q",
            "--no-color",
            "--timeout",
            "1.5",
            "--level",
            "-3",
            "prod",
            "--",
            "--x",
            "y",
        ]
    );
    let cli: Cli = parse_without_env(&argv).unwrap();
    assert_eq!(
        cli,
        Cli {
            verbose: true,
            cwd: None,
            cmd: Cmd::Deploy(DeployArgs {
                env: Env::Prod,
                tag: vec!["a".into(), "b".into()],
                q: 2,
                color: false,
                timeout: 1.5,
                token: None,
                level: Some(-3),
                extra: vec!["--x".into(), "y".into()],
            }),
        }
    );
}

#[test]
fn defaults_nulls_and_zero_counts_add_nothing() {
    let argv = to_argv(
        "deploy",
        json!({"env": "dev", "color": true, "verbose": false, "q": 0, "token": null, "tag": []}),
    )
    .unwrap();
    assert_eq!(argv, ["fixture-cli", "deploy", "dev"]);
}

#[test]
fn nested_paths_and_paths_round_trip() {
    let argv = to_argv(
        "db_migrate",
        json!({"dry_run": true, "steps": 3, "cwd": "/srv"}),
    )
    .unwrap();
    assert_eq!(
        argv,
        [
            "fixture-cli",
            "--cwd",
            "/srv",
            "db",
            "migrate",
            "--dry-run",
            "--steps",
            "3"
        ]
    );
    let cli: Cli = parse_without_env(&argv).unwrap();
    assert_eq!(cli.cwd, Some(PathBuf::from("/srv")));
    assert_eq!(
        cli.cmd,
        Cmd::Db(DbCmd::Migrate {
            dry_run: true,
            steps: Some(3)
        })
    );
}

#[test]
fn unknown_keys_are_named_with_the_alternatives() {
    let err = to_argv("db_seed", json!({"fle": "x"})).unwrap_err();
    assert_eq!(
        err.to_string(),
        "unknown argument \"fle\"; expected one of: verbose, cwd, file"
    );
}

#[test]
fn wrong_json_types_are_refused() {
    let err = to_argv("deploy", json!({"env": "dev", "q": "two"})).unwrap_err();
    assert_eq!(
        err.to_string(),
        "argument \"q\" must be a non-negative integer"
    );
    let err = to_argv("deploy", json!({"env": "dev", "verbose": "yes"})).unwrap_err();
    assert_eq!(err.to_string(), "argument \"verbose\" must be a boolean");
}

#[test]
fn clap_validates_what_the_schema_cannot() {
    let argv = to_argv("deploy", json!({"env": "staging"})).unwrap();
    let err = parse_without_env::<Cli>(&argv).unwrap_err();
    let text = render_clap_error(&err);
    assert!(text.contains("invalid value 'staging'"), "{text}");
    assert!(!text.contains("Usage:"), "{text}");
    assert!(!text.contains("--help"), "{text}");
    assert!(!text.contains('\u{1b}'), "{text}");

    let argv = to_argv("deploy", JsonObject::new().into()).unwrap();
    let text = render_clap_error(&parse_without_env::<Cli>(&argv).unwrap_err());
    assert!(text.contains("required"), "{text}");
}

#[test]
fn strings_with_spaces_stay_one_element() {
    let argv = to_argv("db_seed", json!({"file": "/tmp/my seeds.sql"})).unwrap();
    assert_eq!(
        argv,
        ["fixture-cli", "db", "seed", "--file", "/tmp/my seeds.sql"]
    );
}

#[test]
fn parse_without_env_matches_clap_when_no_env_is_set() {
    use clap::Parser as _;
    for (tool, args) in [
        ("db_migrate", json!({"steps": 3})),
        ("db_migrate", json!({"verbose": true, "cwd": "/x"})),
        ("db_seed", json!({"file": "a b"})),
        (
            "deploy",
            json!({"env": "dev", "tag": ["a"], "q": 1, "level": -1, "extra": ["--x"]}),
        ),
        ("danger_wipe", json!({})),
    ] {
        let argv = to_argv(tool, args).unwrap();
        // `FIXTURE_TOKEN` is the only env-backed arg and is never set for `cargo test`.
        assert_eq!(
            parse_without_env::<Cli>(&argv).unwrap(),
            Cli::try_parse_from(&argv).unwrap(),
            "{argv:?}"
        );
    }
}
