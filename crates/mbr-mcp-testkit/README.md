# mbr-mcp-testkit

Tests only. Drives MCP servers the way a client does: a synchronous stdio JSON-RPC client for
the real binary, an in-process duplex client, fake binaries on `PATH`, and `tools/list`
snapshot assertions.

```toml
[dev-dependencies]
mbr-mcp-testkit = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.4.0" }
```

```rust
let client = StdioClient::spawn(env!("CARGO_BIN_EXE_my-mcp"), tempdir.path(), &[])?;
assert_tools_advertised(&client, &["hello", "wipe"]);
assert_tools_match_snapshot(&client, "tests/fixtures/tools.json"); // MBR_UPDATE_SNAPSHOTS=1 to bless
```

## What is in the box

- `StdioClient` (10 s per request, child killed on drop) and `duplex_client`.
- `FakeBin`: scripted stubs matched by argv prefix; unscripted calls exit 127 (unix).
- `assert_tools_advertised`, `assert_tools_match_snapshot`, `build_example`.
- `PROTOCOL_VERSION = "2025-06-18"`.

See [`llms.md`](llms.md) and [`docs/guides/mcp.md`](../../docs/guides/mcp.md).
