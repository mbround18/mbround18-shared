//! US1 and US6 end to end: the `minimal-stdio` example spoken to over real stdio.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{
    io::Read,
    path::PathBuf,
    process::{Command, Stdio},
};

use mbr_mcp_testkit::{
    PROTOCOL_VERSION, StdioClient, assert_tools_advertised, example_bin::build_example,
};
use rmcp::model::CallToolResult;
use serde_json::{Value, json};

fn bin() -> PathBuf {
    build_example("mbr-mcp-core", "minimal-stdio").unwrap()
}

fn spawn(env: &[(&str, &str)]) -> StdioClient {
    StdioClient::spawn(bin(), env!("CARGO_MANIFEST_DIR"), env).unwrap()
}

fn text(result: &CallToolResult) -> &str {
    &result.content[0].as_text().unwrap().text
}

#[test]
fn handshake_and_info_match_the_fixture() {
    let client = spawn(&[]);
    let info = client.server_info();
    assert_eq!(info.protocol_version.as_str(), PROTOCOL_VERSION);
    assert_eq!(info.server_info.name, "minimal-stdio");
    assert!(info.instructions.as_deref().is_some_and(|i| !i.is_empty()));

    let path = format!(
        "{}/tests/fixtures/initialize-minimal.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let mut want: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut got = client.initialize_result().clone();
    for v in [&mut want, &mut got] {
        v["serverInfo"]["version"] = Value::Null;
    }
    assert_eq!(got, want);
}

#[test]
fn lists_and_calls_tools() {
    let client = spawn(&[]);
    let mut names: Vec<String> = client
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
    assert_eq!(
        echo.structured_content,
        Some(json!({"text": "hi", "skipped": 0}))
    );
    assert_ne!(echo.is_error, Some(true));
}

#[test]
fn stderr_has_logs_but_no_ansi() {
    let mut cmd = Command::new(bin());
    cmd.env("EXAMPLE_MCP_LOG", "debug").stderr(Stdio::piped());
    let mut client = StdioClient::spawn_command(cmd).unwrap();
    let mut stderr = client.take_stderr().unwrap();
    let reader = std::thread::spawn(move || {
        let mut s = String::new();
        stderr.read_to_string(&mut s).unwrap();
        s
    });
    client.tools().unwrap();
    drop(client);
    let logs = reader.join().unwrap();
    assert!(logs.contains("starting minimal-stdio"), "{logs}");
    assert!(!logs.contains("\x1b["), "ANSI escape on stderr:\n{logs}");
}

#[test]
fn wipe_needs_confirm() {
    let client = spawn(&[]);
    let wipe = client.call("wipe", json!({})).unwrap();
    assert_eq!(wipe.is_error, Some(true));
    assert!(
        text(&wipe).contains("pass confirm: true"),
        "{}",
        text(&wipe)
    );
    let confirmed = client.call("wipe", json!({"confirm": true})).unwrap();
    assert_ne!(confirmed.is_error, Some(true));
}

#[test]
fn read_only_and_budget() {
    let mut cmd = Command::new(bin());
    cmd.args(["--read-only", "--max-bytes", "1000"]);
    let client = StdioClient::spawn_command(cmd).unwrap();

    let wipe = client.call("wipe", json!({"confirm": true})).unwrap();
    assert_eq!(wipe.is_error, Some(true));
    assert!(text(&wipe).contains("read-only"), "{}", text(&wipe));

    let footer = "[1 skipped: raise max_bytes or narrow the request]";
    let echo = client
        .call("echo", json!({"text": "x".repeat(5000)}))
        .unwrap();
    let body = text(&echo);
    assert!(body.ends_with(footer), "{body}");
    assert!(body.len() <= 1000 + footer.len());
    assert_eq!(echo.structured_content.as_ref().unwrap()["skipped"], 1);

    let tools = client.tools().unwrap();
    let hint = |name: &str| {
        tools
            .iter()
            .find(|t| t.name == name)
            .unwrap()
            .annotations
            .clone()
            .unwrap()
    };
    assert_eq!(hint("wipe").destructive_hint, Some(true));
    assert_eq!(hint("echo").read_only_hint, Some(true));
}
