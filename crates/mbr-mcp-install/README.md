# mbr-mcp-install

Register an MCP server with Claude, Gemini and Copilot: merge one `mcpServers` entry into each
assistant's config file without disturbing anything else, atomically and idempotently.

```toml
[dependencies]
mbr-mcp-install = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.5.0" }
```

```sh
cargo install --locked --git https://github.com/mbround18/mbround18-shared mbr-mcp-install --features cli
mbr-mcp-install add dockerops --command dockerops-mcp --targets claude --targets gemini
mbr-mcp-install remove dockerops --targets claude
```

## What is in the box

- `install` / `uninstall` for `Target::{Claude, Gemini, Copilot}`, and `install_at` /
  `uninstall_at` for an explicit path.
- Key order, indentation (spaces or tabs), trailing newline and file mode are kept; an install
  followed by an uninstall gives back the original bytes.
- A file that is not valid JSON is reported and never written.
- `cli` feature: the `mbr-mcp-install` binary behind [`mk/mcp.mk`](../../mk/README.md).

See [`llms.md`](llms.md) and [`docs/guides/mcp.md`](../../docs/guides/mcp.md).
