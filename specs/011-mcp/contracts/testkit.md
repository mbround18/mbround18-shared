# Contract: testkit (`mbr-mcp-testkit`)

## Protocol version

- `pub const PROTOCOL_VERSION: &str = "2025-06-18"`.
- `tests/protocol_version.rs`: asserts `ProtocolVersion::SUPPORTED.iter().any(|v| v.as_str() == PROTOCOL_VERSION)`; prints `LATEST_WITH_INITIALIZE` so a bump is a visible one-line decision (research R11).

## `StdioClient`

| Call | Behaviour |
|---|---|
| `spawn(bin, cwd, env)` | `std::process::Command::new(bin).current_dir(cwd).envs(env)`, stdin/stdout piped, stderr inherited; starts a reader thread forwarding stdout lines on a channel; sends `initialize` (`protocolVersion: PROTOCOL_VERSION`, `clientInfo {name: "mbr-mcp-testkit", version}`, `capabilities {}`), then `notifications/initialized`. Stores `server_info`. Any non-JSON stdout line → `Error::Protocol("non-JSON on stdout: ..")` (this is the stdout-cleanliness check). |
| `request(method, params) -> Value` | Writes one JSON-RPC line with incrementing `id`; waits ≤ 10 s for the matching `id`; `error` → `Error::Rpc`. Notifications from the server are buffered and ignored. |
| `notify(method, params)` | One line, no `id`, no wait. |
| `tools() -> Vec<Tool>` | `tools/list` (single page; `nextCursor` followed if present). |
| `call(name, args) -> CallToolResult` | `tools/call`. |
| `Drop` | `kill()` then `wait()`; never blocks on a hung child beyond the kill. |

## `duplex_client(server) -> (RunningService<RoleClient, ()>, JoinHandle<()>)`

`tokio::io::duplex(4096)`; server task `server.serve(server_transport)` spawned and awaited inside the `JoinHandle`; client `().serve(client_transport).await`. Dropping the client ends the server task.

## `FakeBin`

| Call | Behaviour |
|---|---|
| `new(name)` | Tempdir with an executable `name` bash script (`#[cfg(unix)]`). |
| `reply_on(argv_prefix, stdout, status)` | Match when the argv (as `"$@"`, space-joined) starts with the joined prefix; prints stdout, exits `status`. First registered match wins. |
| `reply_stderr(argv_prefix, stderr, status)` | Same, on stderr. |
| default | Unmatched → stderr `unscripted: <argv>`, exit 127. |
| `path_env()` | `<dir>:$PATH`; pass as `("PATH", ..)` to `StdioClient::spawn` or to `std::env::set_var` in a single-threaded test. `spawn` of a `FakeBin`-aware client asserts the shim resolves before the real binary. |
| `calls()` | Each invocation's argv (JSON array per line in `<dir>/calls`), in order. |

## Assertions

| Fn | Failure message |
|---|---|
| `assert_tools_advertised(&client, &["ps", "logs"])` | `tools not advertised: ["logs"] (advertised: [...])` |
| `assert_tools_match_snapshot(&client, path)` | Pretty JSON of tools sorted by name compared to the file; on mismatch prints a unified diff (`similar`); `MBR_UPDATE_SNAPSHOTS=1` rewrites the file and passes. Missing file with the env unset → fails with the command to create it. |

## Self-tests

- `tests/stdio_client.rs` needs the `examples/minimal-stdio` binary from `mbr-mcp-core`. Cargo does not expose `CARGO_BIN_EXE_*` for another crate's examples, so the test builds it once (`OnceLock`) with `std::process::Command::new(env!("CARGO"))` running `build --example minimal-stdio -p mbr-mcp-core` and uses the path under `target/<profile>/examples/`. Offline: no dependency fetch is needed because the workspace lockfile already covers it.
- Asserts: handshake at `PROTOCOL_VERSION`; `tools()` names `== ["echo", "wipe"]`; `call("echo", {"text": "hi"})` text is `hi` with `structuredContent`; `call("wipe", {})` is `isError` with text containing `pass confirm: true`; spawned with `--read-only`, `call("wipe", {"confirm": true})` is `isError` with text containing `read-only`; every stdout line parsed as JSON.
- `tests/duplex.rs`: `duplex_client(Minimal::new())` lists two tools and calls `echo` with no process spawn.
- `tests/fakebin.rs`: `FakeBin::new("docker").reply_on(&["ps"], "CONTAINER\n", 0)`; run `docker ps --all` via `sh -c` with `PATH = fake.path_env()`; stdout is `CONTAINER\n`, `calls() == [["ps", "--all"]]`; unmatched `docker rm x` exits 127.
