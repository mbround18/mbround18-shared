## Purpose
Test helpers for MCP servers, independent of `mbr-mcp-core`.

- **`StdioClient`**: a synchronous, hand-rolled JSON-RPC client over a child's stdin/stdout.
  - `spawn(bin, cwd, env)` and `spawn_command(Command)` run the child; stderr is inherited unless you pipe it and `take_stderr()`. Both do the `initialize` handshake at `PROTOCOL_VERSION` (`2025-06-18`) plus `notifications/initialized`.
  - Requests: `request(method, params)` and `notify(method, params)`. `tools()` follows `nextCursor`. `call(name, args) -> CallToolResult`.
  - Accessors: `server_info()`, `initialize_result()`, `pid()`, `notifications()`.
  - Every request waits at most 10 s. Server notifications are buffered rather than mistaken for replies. Drop kills and reaps the child.
- **`duplex_client(server).await`**: an rmcp `RunningService<RoleClient, ()>` wired to `server` over an in-memory duplex, plus the server's `JoinHandle`.
- **`FakeBin::new("docker")`** (unix): a bash stub in a tempdir.
  - `.reply_on(&["ps"], stdout, status)?` and `.reply_stderr(..)` script it. The first word-boundary prefix match wins; an empty prefix matches everything.
  - An unscripted call prints `unscripted: <argv>` and exits 127.
  - `calls()` returns each argv. `path_env()` puts the stub first on `PATH`; `assert_resolves(path)` checks that it wins.
- **Assertions:**
  - `assert_tools_advertised(&client, &[..])` panics with `tools not advertised: [..] (advertised: [..])`.
  - `assert_tools_match_snapshot(&client, path)` and `assert_tool_list_matches_snapshot(&tools, path)` compare against a committed JSON file and print a unified diff.
  - `snapshot_json(&tools)` is the canonical form: pretty JSON, keys sorted recursively, tools by name, trailing newline.
- **`build_example(package, example)`**: runs `cargo build --example` once per process and returns the executable path.

## When not to use
- Do not use `StdioClient` from async code that must not block. It is synchronous with a reader thread; inside tokio, call it from `spawn_blocking` or use `duplex_client`.
- Do not use it as a production MCP client; it speaks just enough JSON-RPC to test a server.
- Do not use `FakeBin` on Windows (it is `#[cfg(unix)]` and needs `bash`), or to fake a binary the server resolves by absolute path.
  - Point the server's own override at `fake.bin()` instead, for example `DOCKEROPS_MCP_DOCKER_BIN`.
- Do not hand-write snapshot files. Run once with `MBR_UPDATE_SNAPSHOTS=1` and review the diff.
- Do not depend on it outside `[dev-dependencies]`.

## Features
None. `duplex_client` needs a tokio runtime (`#[tokio::test]`). `FakeBin` is compiled on unix only.

## Environment
- `MBR_UPDATE_SNAPSHOTS=1` (`UPDATE_SNAPSHOTS_ENV`) makes the snapshot assertions write the file instead of comparing.
  - A missing snapshot without it panics, naming the command that creates it.
- `CARGO` (set by cargo) is what `build_example` invokes.
- The child gets the test's environment plus the `env` pairs passed to `spawn`.

## Wiring example
```rust
use mbr_mcp_testkit::{FakeBin, StdioClient, assert_tools_advertised, assert_tools_match_snapshot, build_example};
use serde_json::json;

#[test]
fn every_tool_is_advertised() {
    let bin = build_example("mbr-mcp-core", "minimal-stdio").unwrap();   // or env!("CARGO_BIN_EXE_my-mcp")
    let client = StdioClient::spawn(&bin, std::env::temp_dir(), &[]).unwrap();
    assert_tools_advertised(&client, &["echo", "wipe"]);
    assert_tools_match_snapshot(&client, concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/tools.json"));
}

#[test]
fn ps_through_a_fake_docker() {
    let docker = FakeBin::new("docker").unwrap()
        .reply_on(&["ps"], "{\"Names\":\"web\"}\n", 0).unwrap();
    let path = docker.path_env();
    let client = StdioClient::spawn(env!("CARGO_BIN_EXE_dockerops-mcp"), ".", &[("PATH", path.as_str())]).unwrap();
    let result = client.call("ps", json!({})).unwrap();
    assert_ne!(result.is_error, Some(true));
    assert_eq!(docker.calls().unwrap()[0][0], "ps");
}

#[tokio::test]
async fn in_process() {
    let (client, server) = mbr_mcp_testkit::duplex_client(MyServer::new()).await.unwrap();
    let tools = client.list_all_tools().await.unwrap();
    assert!(tools.iter().any(|t| t.name == "echo"));
    client.cancel().await.unwrap();
    server.await.unwrap();
}
```

## Test adapter
This crate is the test adapter. Its own tests are the reference uses:
- `tests/stdio_framing.rs` runs bash fake servers for framing and error paths.
- `tests/stdio_client.rs` runs the real `minimal-stdio` example.
- `tests/duplex.rs`, `tests/fakebin.rs` and `tests/protocol_version.rs` cover the rest. `protocol_version.rs` pins `PROTOCOL_VERSION` to a version rmcp still knows.
