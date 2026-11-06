# mk/

Make fragments shared by sibling repos. Each one is self-contained: copy it into the
consuming repo (no submodule, no network at build time) and `include` it.

## `mcp.mk`

The standard targets for an MCP server repo: `help install uninstall build test lint fmt
fmt-check check clean`.

### Vendoring it

```sh
mkdir -p mk
curl -fsSL https://raw.githubusercontent.com/mbround18/mbround18-shared/main/mk/mcp.mk -o mk/mcp.mk
```

Then replace the repo's `Makefile` with:

```make
MCP_BIN     := dockerops-mcp      # required: binary name, built from apps/$(MCP_BIN)
MCP_TARGETS ?= claude             # space-separated: claude gemini copilot
MCP_ARGS    ?=                    # arguments the assistant passes to the server
MCP_ENV     ?=                    # KEY=VALUE pairs for the server's environment
include mk/mcp.mk
```

Commit `mk/mcp.mk` with the repo. To pick up a newer version, download it again and review the
diff. Add your own targets below the `include`; give them a `## description` comment and
`make help` lists them too.

### Variables

| Variable | Default | Meaning |
|---|---|---|
| `MCP_BIN` | required | Binary name and the key under `mcpServers` |
| `MCP_APP` | `apps/$(MCP_BIN)` | Path given to `cargo install --path` |
| `MCP_TARGETS` | `claude` | Assistant configs to write: `claude`, `gemini`, `copilot` |
| `MCP_ARGS` | empty | Each word becomes one `--args` value |
| `MCP_ENV` | empty | Each `KEY=VALUE` word becomes one `--env` value |
| `MCP_INSTALL` | `mbr-mcp-install` | The config-merge tool |
| `CARGO` | `cargo` | Cargo binary |

### The installer

`make install` and `make uninstall` need `mbr-mcp-install` on `PATH`. The fragment never
installs it; when it is missing the recipe prints the command and fails:

```sh
cargo install --locked --git https://github.com/mbround18/mbround18-shared mbr-mcp-install --features cli
```

Set `CLAUDE_CONFIG_PATH`, `GEMINI_CONFIG_PATH` or `COPILOT_CONFIG_PATH` to write somewhere other
than the default config file, for example a scratch file while trying it out.
