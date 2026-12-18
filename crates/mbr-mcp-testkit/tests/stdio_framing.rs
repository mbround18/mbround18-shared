//! `StdioClient` framing against scripted fake servers: replies matched by `id`,
//! notifications buffered, `nextCursor` followed, non-JSON stdout rejected, deadlines.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf};

use mbr_mcp_testkit::{Error, StdioClient};
use serde_json::json;
use tempfile::TempDir;

const INIT: &str = r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"fake","version":"0"}}}"#;

/// A bash "server" that answers the handshake, then runs `body` (one reply per request).
fn server(body: &str) -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("server");
    let script = format!(
        "#!/usr/bin/env bash\nread -r _init\necho '{INIT}'\nread -r _initialized\n{body}\nsleep 30\n"
    );
    fs::write(&bin, script).unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    (dir, bin)
}

#[test]
fn handshake_stores_server_info() {
    let (dir, bin) = server("");
    let client = StdioClient::spawn(&bin, dir.path(), &[]).unwrap();
    assert_eq!(client.server_info().server_info.name, "fake");
    assert_eq!(client.initialize_result()["serverInfo"]["name"], "fake");
}

#[test]
fn notifications_are_buffered_and_replies_matched_by_id() {
    let (dir, bin) = server(concat!(
        "read -r _req\n",
        r#"echo '{"jsonrpc":"2.0","method":"notifications/message","params":{"level":"info","data":"x"}}'"#,
        "\n",
        r#"echo '{"jsonrpc":"2.0","id":2,"result":{"pong":true}}'"#,
    ));
    let client = StdioClient::spawn(&bin, dir.path(), &[]).unwrap();
    assert_eq!(
        client.request("ping", json!({})).unwrap(),
        json!({"pong": true})
    );
    assert_eq!(client.notifications().len(), 1);
}

#[test]
fn tools_follow_next_cursor() {
    let (dir, bin) = server(concat!(
        "read -r _req\n",
        r#"echo '{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"a","inputSchema":{"type":"object"}}],"nextCursor":"p2"}}'"#,
        "\nread -r req\n",
        r#"case "$req" in *'"cursor":"p2"'*) echo '{"jsonrpc":"2.0","id":3,"result":{"tools":[{"name":"b","inputSchema":{"type":"object"}}]}}';; esac"#,
    ));
    let client = StdioClient::spawn(&bin, dir.path(), &[]).unwrap();
    let names: Vec<_> = client
        .tools()
        .unwrap()
        .into_iter()
        .map(|t| t.name)
        .collect();
    assert_eq!(names, ["a", "b"]);
}

#[test]
fn rpc_errors_surface() {
    let (dir, bin) = server(concat!(
        "read -r _req\n",
        r#"echo '{"jsonrpc":"2.0","id":2,"error":{"code":-32601,"message":"nope"}}'"#,
    ));
    let client = StdioClient::spawn(&bin, dir.path(), &[]).unwrap();
    let err = client.request("x", json!({})).unwrap_err();
    assert!(matches!(err, Error::Rpc { code: -32601, .. }), "{err}");
    assert_eq!(err.to_string(), "json-rpc error -32601: nope");
}

#[test]
fn non_json_on_stdout_is_a_protocol_error() {
    let (dir, bin) = server("read -r _req\necho 'starting up...'");
    let client = StdioClient::spawn(&bin, dir.path(), &[]).unwrap();
    let err = client.request("x", json!({})).unwrap_err();
    assert_eq!(
        err.to_string(),
        "protocol error: non-JSON on stdout: starting up..."
    );
}

#[test]
fn closed_stdout_is_a_protocol_error() {
    // Close stdout only and stay alive: with `exit 0` stdin closed too, so the request's
    // write could hit the dead pipe first and fail as `Io` (Broken pipe) instead.
    let (dir, bin) = server("exec 1>&-");
    let client = StdioClient::spawn(&bin, dir.path(), &[]).unwrap();
    let err = client.request("x", json!({})).unwrap_err();
    assert!(matches!(err, Error::Protocol(_)), "{err}");
}

#[test]
fn missing_binary_is_a_spawn_error() {
    let err = StdioClient::spawn("/nonexistent/mcp-server", ".", &[]).unwrap_err();
    assert!(
        err.to_string()
            .starts_with("cannot spawn /nonexistent/mcp-server: "),
        "{err}"
    );
}
