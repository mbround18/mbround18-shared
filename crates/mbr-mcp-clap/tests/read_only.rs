//! `--read-only` lists only read-only tools and refuses the rest.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../examples/support/fixture_cli.rs"]
mod fixture_cli;

use mbr_mcp_clap::ClapServer;
use mbr_mcp_testkit::duplex_client;
use rmcp::model::CallToolRequestParams;
use serde_json::json;

#[tokio::test]
async fn read_only_hides_and_refuses_mutating_tools() {
    let server = ClapServer::new(fixture_cli::bridge().unwrap(), fixture_cli::run).read_only(true);
    let (c, _task) = duplex_client(server).await.unwrap();
    let names: Vec<String> = c
        .list_all_tools()
        .await
        .unwrap()
        .into_iter()
        .map(|t| t.name.to_string())
        .collect();
    assert_eq!(names, ["status"]);

    let serde_json::Value::Object(args) = json!({"env": "dev"}) else {
        unreachable!()
    };
    let r = c
        .call_tool(CallToolRequestParams::new("deploy").with_arguments(args))
        .await
        .unwrap();
    assert_eq!(r.is_error, Some(true));
    let text: String = r
        .content
        .iter()
        .filter_map(|c| c.as_text().map(|t| t.text.clone()))
        .collect();
    assert_eq!(text, "refused: deploy is not allowed in read-only mode");

    let r = c
        .call_tool(CallToolRequestParams::new("status"))
        .await
        .unwrap();
    assert_ne!(r.is_error, Some(true));
}
