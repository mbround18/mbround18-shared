//! Tool list and input schemas derived from the fixture CLI.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../examples/support/fixture_cli.rs"]
mod fixture_cli;

use clap::{Arg, ArgAction, Command};
use mbr_mcp_clap::{Bridge, Error, ToolSpec};
use mbr_mcp_testkit::assert_tool_list_matches_snapshot;
use serde_json::{Value, json};

const SNAPSHOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/tools.json");

fn schema(name: &str) -> Value {
    let bridge = fixture_cli::bridge().unwrap();
    Value::Object(bridge.tool(name).unwrap().input_schema())
}

#[test]
fn leaves_become_tools_and_hidden_help_and_mcp_do_not() {
    let bridge = fixture_cli::bridge().unwrap();
    let names: Vec<&str> = bridge.tools().keys().map(String::as_str).collect();
    assert_eq!(
        names,
        ["danger_wipe", "db_migrate", "db_seed", "deploy", "status"]
    );
    assert_eq!(bridge.mcp_path(), ["mcp"]);
    assert_eq!(bridge.bin(), "fixture-cli");
    assert!(bridge.version().is_some());
}

#[test]
fn tool_list_matches_snapshot() {
    let tools: Vec<_> = fixture_cli::bridge()
        .unwrap()
        .tools()
        .values()
        .map(ToolSpec::tool)
        .collect();
    assert_tool_list_matches_snapshot(&tools, SNAPSHOT);
}

#[test]
fn globals_appear_on_every_tool() {
    let bridge = fixture_cli::bridge().unwrap();
    for spec in bridge.tools().values() {
        let props = &Value::Object(spec.input_schema())["properties"];
        assert_eq!(props["verbose"]["type"], "boolean", "{}", spec.name);
        assert_eq!(props["cwd"]["format"], "path", "{}", spec.name);
    }
}

#[test]
fn every_arg_kind_maps_to_its_schema() {
    let s = schema("deploy");
    let p = &s["properties"];
    assert_eq!(s["required"], json!(["env"]));
    assert_eq!(s["additionalProperties"], false);
    assert_eq!(p["env"]["enum"], json!(["dev", "prod"]));
    assert_eq!(
        p["tag"],
        json!({"type": "array", "items": {"type": "string"}, "description": "Image tags to deploy"})
    );
    assert_eq!(p["q"]["type"], "integer");
    assert_eq!(p["q"]["minimum"], 0);
    assert_eq!(p["color"]["default"], true);
    assert_eq!(
        p["color"]["description"],
        "Disable colour (false passes --no-color)"
    );
    assert_eq!(p["timeout"]["type"], "number");
    assert_eq!(p["timeout"]["default"], 2.5);
    assert_eq!(
        p["token"]["description"],
        "Registry token (env: FIXTURE_TOKEN)"
    );
    assert_eq!(p["level"]["minimum"], -128);
    assert_eq!(p["level"]["maximum"], 127);
    assert_eq!(p["extra"]["type"], "array");

    let migrate = schema("db_migrate");
    assert_eq!(migrate["properties"]["steps"]["minimum"], 0);
    assert!(migrate.get("required").is_none());
    assert_eq!(schema("db_seed")["required"], json!(["file"]));
}

#[test]
fn destructive_tools_take_confirm_and_carry_hints() {
    let bridge = fixture_cli::bridge().unwrap();
    let wipe = bridge.tool("danger_wipe").unwrap();
    assert!(wipe.needs_confirm());
    assert_eq!(
        Value::Object(wipe.input_schema())["properties"]["confirm"]["type"],
        "boolean"
    );
    let tool = wipe.tool();
    let hints = tool.annotations.unwrap();
    assert_eq!(hints.destructive_hint, Some(true));
    assert!(bridge.tool("status").unwrap().is_read_only());
    assert!(!bridge.tool("deploy").unwrap().is_read_only());
}

#[test]
fn annotating_an_unknown_path_fails() {
    let err = fixture_cli::bridge()
        .unwrap()
        .annotate("db nope", mbr_mcp_clap::Annotations::read_only())
        .unwrap_err();
    assert!(matches!(err, Error::UnknownPath(_)), "{err}");
}

#[test]
fn colliding_tool_names_are_rejected() {
    let cmd = Command::new("c")
        .subcommand(Command::new("a-b"))
        .subcommand(Command::new("a").subcommand(Command::new("b")));
    let err = Bridge::<()>::from_command(cmd).unwrap_err();
    assert_eq!(
        err.to_string(),
        "tool name `a_b` is used by both `a-b` and `a b`; rename one of the subcommands"
    );
}

#[test]
fn hidden_args_are_left_out() {
    let cmd = Command::new("c").subcommand(
        Command::new("run")
            .arg(Arg::new("shown").long("shown").action(ArgAction::SetTrue))
            .arg(Arg::new("secret").long("secret").hide(true)),
    );
    let bridge = Bridge::<()>::from_command(cmd).unwrap();
    let props = &Value::Object(bridge.tool("run").unwrap().input_schema())["properties"];
    assert!(props.get("shown").is_some());
    assert!(props.get("secret").is_none());
}

#[test]
fn without_confirm_drops_the_confirm_property() {
    let bridge = fixture_cli::bridge()
        .unwrap()
        .annotate(
            "danger_wipe",
            mbr_mcp_clap::Annotations::destructive().without_confirm(),
        )
        .unwrap();
    let wipe = bridge.tool("danger_wipe").unwrap();
    assert!(!wipe.needs_confirm());
    assert!(
        Value::Object(wipe.input_schema())["properties"]
            .get("confirm")
            .is_none()
    );
}
