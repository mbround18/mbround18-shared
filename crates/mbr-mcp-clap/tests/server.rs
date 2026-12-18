//! `ClapServer` over an in-memory transport.
#![allow(clippy::unwrap_used, clippy::expect_used)]
// rmcp 3.16 marks `RunningService` as a significant drop; each test holds its client to the end.
#![allow(clippy::significant_drop_tightening)]

#[path = "../examples/support/fixture_cli.rs"]
mod fixture_cli;

use fixture_cli::{Cli, run};
use mbr_mcp_clap::{ClapServer, Handler, sync_handler};
use mbr_mcp_testkit::duplex_client;
use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::service::{RoleClient, RunningService};
use serde_json::{Value, json};

async fn client(server: ClapServer<Cli, impl Handler<Cli>>) -> RunningService<RoleClient, ()> {
    duplex_client(server).await.unwrap().0
}

async fn call(
    client: &RunningService<RoleClient, ()>,
    name: &str,
    args: Value,
) -> Result<CallToolResult, rmcp::ServiceError> {
    let Value::Object(args) = args else {
        panic!("args must be an object")
    };
    client
        .call_tool(CallToolRequestParams::new(name.to_owned()).with_arguments(args))
        .await
}

fn text(r: &CallToolResult) -> String {
    r.content
        .iter()
        .filter_map(|c| c.as_text().map(|t| t.text.clone()))
        .collect()
}

#[tokio::test]
async fn lists_every_tool_and_server_info() {
    let c = client(ClapServer::new(fixture_cli::bridge().unwrap(), run)).await;
    let names: Vec<String> = c
        .list_all_tools()
        .await
        .unwrap()
        .into_iter()
        .map(|t| t.name.to_string())
        .collect();
    assert_eq!(
        names,
        ["danger_wipe", "db_migrate", "db_seed", "deploy", "status"]
    );
    let info = c.peer_info().unwrap();
    assert_eq!(info.server_info.as_ref().unwrap().name, "fixture-cli");
}

#[tokio::test]
async fn a_call_runs_the_handler_with_the_parsed_cli() {
    let c = client(ClapServer::new(fixture_cli::bridge().unwrap(), run)).await;
    let r = call(&c, "deploy", json!({"env": "dev", "tag": ["v1"]}))
        .await
        .unwrap();
    assert_ne!(r.is_error, Some(true));
    let t = text(&r);
    assert!(
        t.contains("Deploy(DeployArgs { env: Dev, tag: [\"v1\"]"),
        "{t}"
    );
    assert_eq!(r.structured_content, Some(json!({"ok": true})));
}

#[tokio::test]
async fn clap_errors_come_back_as_tool_errors() {
    let c = client(ClapServer::new(fixture_cli::bridge().unwrap(), run)).await;
    let r = call(&c, "deploy", json!({})).await.unwrap();
    assert_eq!(r.is_error, Some(true));
    assert!(text(&r).contains("required"), "{}", text(&r));

    let r = call(&c, "deploy", json!({"env": "dev", "bogus": 1}))
        .await
        .unwrap();
    assert_eq!(r.is_error, Some(true));
    assert!(
        text(&r).starts_with("unknown argument \"bogus\""),
        "{}",
        text(&r)
    );
}

#[tokio::test]
async fn destructive_tools_need_confirm() {
    let c = client(ClapServer::new(fixture_cli::bridge().unwrap(), run)).await;
    let r = call(&c, "danger_wipe", json!({})).await.unwrap();
    assert_eq!(r.is_error, Some(true));
    assert_eq!(
        text(&r),
        "refused: danger_wipe is destructive; pass confirm: true to proceed"
    );
    let r = call(&c, "danger_wipe", json!({"confirm": "yes"}))
        .await
        .unwrap();
    assert_eq!(text(&r), "argument \"confirm\" must be a boolean");

    let r = call(&c, "danger_wipe", json!({"confirm": true}))
        .await
        .unwrap();
    assert_ne!(r.is_error, Some(true));
    assert!(text(&r).contains("Danger(Wipe)"), "{}", text(&r));
}

#[tokio::test]
async fn unknown_tools_are_protocol_errors() {
    let c = client(ClapServer::new(fixture_cli::bridge().unwrap(), run)).await;
    assert!(call(&c, "nope", json!({})).await.is_err());
}

#[tokio::test]
async fn handler_errors_keep_the_partial_output() {
    let handler = sync_handler(|_cli: Cli, out: &mut mbr_mcp_clap::Output| {
        use std::io::Write as _;
        writeln!(out, "step 1 done")?;
        Err("step 2 failed".into())
    });
    let c = client(ClapServer::new(fixture_cli::bridge().unwrap(), handler)).await;
    let r = call(&c, "status", json!({})).await.unwrap();
    assert_eq!(r.is_error, Some(true));
    assert_eq!(text(&r), "step 1 done\nstep 2 failed");
}

#[tokio::test]
async fn a_panicking_handler_is_an_internal_error_not_a_dead_server() {
    let handler = sync_handler(
        |_cli: Cli, _out: &mut mbr_mcp_clap::Output| -> mbr_mcp_clap::HandlerResult {
            panic!("boom")
        },
    );
    let c = client(ClapServer::new(fixture_cli::bridge().unwrap(), handler)).await;
    assert!(call(&c, "status", json!({})).await.is_err());
    // The server is still serving.
    assert_eq!(c.list_all_tools().await.unwrap().len(), 5);
}

#[tokio::test]
async fn output_is_cut_to_max_bytes_with_a_footer() {
    let handler = sync_handler(|_cli: Cli, out: &mut mbr_mcp_clap::Output| {
        use std::io::Write as _;
        write!(out, "{}", "é".repeat(100))?;
        Ok(())
    });
    let server = ClapServer::new(fixture_cli::bridge().unwrap(), handler).max_bytes(11);
    let c = client(server).await;
    let r = call(&c, "status", json!({})).await.unwrap();
    assert_eq!(
        text(&r),
        "ééééé\n[1 skipped: raise max_bytes or narrow the request]"
    );
}

#[tokio::test]
async fn rejected_argv_never_reaches_the_handler() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let runs = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&runs);
    let handler = sync_handler(move |_cli: Cli, _out: &mut mbr_mcp_clap::Output| {
        seen.fetch_add(1, Ordering::SeqCst);
        Ok(())
    });
    let c = client(ClapServer::new(fixture_cli::bridge().unwrap(), handler)).await;
    let r = call(&c, "deploy", json!({"env": "staging"})).await.unwrap();
    assert_eq!(r.is_error, Some(true));
    assert!(text(&r).contains("invalid value 'staging'"), "{}", text(&r));
    let r = call(&c, "db_seed", json!({})).await.unwrap();
    assert_eq!(r.is_error, Some(true));
    assert!(text(&r).contains("--file"), "{}", text(&r));
    assert_eq!(runs.load(Ordering::SeqCst), 0);
}
