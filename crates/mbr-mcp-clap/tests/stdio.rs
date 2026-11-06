//! The `fixture-cli` example served over real stdio, in both call modes.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::process::Command;

use mbr_mcp_testkit::{StdioClient, assert_tools_match_snapshot, example_bin::build_example};
use rmcp::model::CallToolResult;
use serde_json::json;

const SNAPSHOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/tools.json");

fn serve(extra_env: &[(&str, &str)]) -> StdioClient {
    let bin = build_example("mbr-mcp-clap", "fixture-cli").unwrap();
    let mut cmd = Command::new(bin);
    cmd.args(["mcp", "serve", "--log", "warn"])
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("FIXTURE_TOKEN", "server-secret")
        .envs(extra_env.iter().copied());
    StdioClient::spawn_command(cmd).unwrap()
}

fn text(r: &CallToolResult) -> String {
    r.content
        .iter()
        .filter_map(|c| c.as_text().map(|t| t.text.clone()))
        .collect()
}

#[test]
fn stdio_tools_match_the_snapshot() {
    assert_tools_match_snapshot(&serve(&[]), SNAPSHOT);
}

#[test]
fn one_call_round_trips() {
    let r = serve(&[]).call("db_migrate", json!({"steps": 2})).unwrap();
    assert_ne!(r.is_error, Some(true), "{}", text(&r));
    assert!(
        text(&r).contains("Migrate { dry_run: false, steps: Some(2) }"),
        "{}",
        text(&r)
    );
}

#[test]
fn mcp_read_only_env_hides_mutating_tools() {
    let client = serve(&[("MCP_READ_ONLY", "1")]);
    let names: Vec<String> = client
        .tools()
        .unwrap()
        .into_iter()
        .map(|t| t.name.to_string())
        .collect();
    assert_eq!(names, ["status"]);
}

#[test]
fn subprocess_calls_rerun_the_binary_with_a_cleared_env() {
    let client = serve(&[("FIXTURE_SUBPROCESS", "1")]);
    let r = client
        .call("deploy", json!({"env": "prod", "q": 1}))
        .unwrap();
    assert_ne!(r.is_error, Some(true), "{}", text(&r));
    let t = text(&r);
    assert!(t.contains("env: Prod, tag: [], q: 1"), "{t}");
    assert!(t.contains("token: None"), "{t}");
    // Stdout of the child is the text; the in-process structured result does not apply.
    assert_eq!(r.structured_content, None);

    let r = client
        .call("danger_wipe", json!({"confirm": true}))
        .unwrap();
    assert!(text(&r).contains("Danger(Wipe)"), "{}", text(&r));
}
