# mbr-mcp-runner

Bounded subprocesses for MCP servers: every call has a deadline, the child is killed when it
overruns, stdout and stderr are drained concurrently, and a scripted fake replaces the OS in
tests.

```toml
[dependencies]
mbr-mcp-runner = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.1.0" }

[dev-dependencies]
mbr-mcp-runner = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.1.0", features = ["testing"] }
```

## What is in the box

- `CommandRunner`: the port. Takes a configured `tokio::process::Command`, a timeout and
  optional stdin; returns `CommandOutput { status, stdout, stderr, timed_out }`.
- `SystemRunner`: the real adapter (`kill_on_drop`, kill on deadline, stdout never inherited).
- `DynRunner`: an `Arc<dyn ..>` wrapper for non-generic server structs.
- `CommandOutput::{ok, value, stdout_lines, failure}`: the helpers every tool used to copy.
- `testing` feature: `ScriptedRunner` with prefix or exact argv matching and call recording.

See [`llms.md`](llms.md) and [`docs/guides/mcp.md`](../../docs/guides/mcp.md).
