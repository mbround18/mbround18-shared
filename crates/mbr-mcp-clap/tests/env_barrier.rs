//! The server's environment never fills a call's arguments (clap `env` fallbacks are off).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::process::Command;

use mbr_mcp_testkit::{StdioClient, example_bin::build_example};
use rmcp::model::CallToolResult;
use serde_json::json;

fn text(r: &CallToolResult) -> String {
    r.content
        .iter()
        .filter_map(|c| c.as_text().map(|t| t.text.clone()))
        .collect()
}

#[test]
fn fixture_token_in_the_server_env_is_not_passed_to_calls() {
    let bin = build_example("mbr-mcp-clap", "fixture-cli").unwrap();
    let mut cmd = Command::new(bin);
    cmd.args(["mcp", "serve", "--log", "warn"])
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("FIXTURE_TOKEN", "secret");
    // `mcp serve` still starts with the variable set.
    let client = StdioClient::spawn_command(cmd).unwrap();

    let r = client.call("deploy", json!({"env": "dev"})).unwrap();
    assert_ne!(r.is_error, Some(true), "{}", text(&r));
    let t = text(&r);
    assert!(t.contains("token: None"), "{t}");
    assert!(!t.contains("secret"), "{t}");

    let r = client
        .call("deploy", json!({"env": "dev", "token": "from-call"}))
        .unwrap();
    assert!(
        text(&r).contains("token: Some(\"from-call\")"),
        "{}",
        text(&r)
    );
}
