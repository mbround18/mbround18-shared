//! Contract `testkit.md` self-tests against the real `minimal-stdio` example from
//! `mbr-mcp-core`, built once through `example_bin::build_example`.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{path::PathBuf, process::Command};

use mbr_mcp_testkit::{
    PROTOCOL_VERSION, StdioClient, assert_tools_advertised, example_bin::build_example,
};
use rmcp::model::CallToolResult;
use serde_json::json;

fn bin() -> PathBuf {
    build_example("mbr-mcp-core", "minimal-stdio").unwrap()
}

fn text(r: &CallToolResult) -> String {
    r.content[0].as_text().unwrap().text.clone()
}

#[test]
fn handshake_tools_and_calls() {
    let client = StdioClient::spawn(bin(), env!("CARGO_MANIFEST_DIR"), &[]).unwrap();
    assert_eq!(
        client.server_info().protocol_version.as_str(),
        PROTOCOL_VERSION
    );

    let mut names: Vec<_> = client
        .tools()
        .unwrap()
        .into_iter()
        .map(|t| t.name.into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["echo", "wipe"]);
    assert_tools_advertised(&client, &["echo", "wipe"]);

    let echo = client.call("echo", json!({"text": "hi"})).unwrap();
    assert_eq!(text(&echo), "hi");
    assert!(echo.structured_content.is_some());

    let wipe = client.call("wipe", json!({})).unwrap();
    assert_eq!(wipe.is_error, Some(true));
    assert!(text(&wipe).contains("pass confirm: true"));
    // Every stdout line so far parsed as JSON, or one of the calls above would have failed.
}

#[test]
fn read_only_from_env() {
    let client = StdioClient::spawn(
        bin(),
        env!("CARGO_MANIFEST_DIR"),
        &[("EXAMPLE_MCP_READ_ONLY", "true")],
    )
    .unwrap();
    let wipe = client.call("wipe", json!({"confirm": true})).unwrap();
    assert_eq!(wipe.is_error, Some(true));
    assert!(text(&wipe).contains("read-only"), "{}", text(&wipe));
}

#[test]
fn missing_tools_are_named() {
    let client = StdioClient::spawn(bin(), env!("CARGO_MANIFEST_DIR"), &[]).unwrap();
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        assert_tools_advertised(&client, &["echo", "logs", "ps"]);
    }))
    .unwrap_err();
    assert_eq!(
        panic.downcast_ref::<String>().unwrap(),
        r#"tools not advertised: ["logs", "ps"] (advertised: ["echo", "wipe"])"#
    );
}

#[test]
fn child_is_killed_on_drop() {
    let client = StdioClient::spawn(bin(), env!("CARGO_MANIFEST_DIR"), &[]).unwrap();
    let pid = client.pid().to_string();
    let alive = || {
        Command::new("kill")
            .args(["-0", &pid])
            .status()
            .unwrap()
            .success()
    };
    assert!(alive());
    drop(client);
    assert!(!alive(), "pid {pid} survived the drop");
}
