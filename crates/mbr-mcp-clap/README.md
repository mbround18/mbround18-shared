# mbr-mcp-clap

Turn a clap CLI into an MCP server. Every visible leaf subcommand becomes a tool whose input
schema mirrors its arguments, and a call runs the CLI's own handler. Add one enum variant and
one `match` arm, and an agent can drive the CLI without ever building a shell command.

```toml
[dependencies]
mbr-mcp-clap = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.2" }
```

```sh
my-cli mcp install --target claude   # registers `my-cli mcp serve`
my-cli mcp serve --read-only         # what the assistant launches
```

## What is in the box

- `McpArgs`: `mcp serve | install | uninstall` for your subcommand enum, and `serve::<Cli, _>`.
- Tools named by path (`db migrate` → `db_migrate`), with types, enums, defaults, bounds and
  `required` taken from clap. Global flags appear on every tool.
- `Bridge::annotate` marks tools read-only or destructive; `--read-only` hides the rest, and a
  destructive tool needs `confirm: true`.
- Calls are parsed by clap with `env` fallbacks switched off, so the server's environment never
  becomes a call's argument. `Mode::Subprocess` re-runs the binary with a cleared environment
  instead of calling the handler in-process.
- Output is capped by `--max-bytes`, with the shared budget footer when cut.

See [`llms.md`](llms.md) for the argument mapping and limitations, and
[`docs/guides/mcp.md`](../../docs/guides/mcp.md).
