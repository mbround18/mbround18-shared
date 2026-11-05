# Contract: install (`mbr-mcp-install` + `mk/mcp.mk`)

## Targets

| `Target` | Default path | Env override | Schema |
|---|---|---|---|
| `Claude` | `~/.claude.json` | `CLAUDE_CONFIG_PATH` | top-level `mcpServers` object |
| `Gemini` | `~/.gemini/settings.json` | `GEMINI_CONFIG_PATH` | top-level `mcpServers` object |
| `Copilot` | `~/.github/copilot/mcp.json` | `COPILOT_CONFIG_PATH` | top-level `mcpServers` object |

`~` is `HOME` (injectable `Lookup`); unset → `Error::NoHome`. Per-repo `.mcp.json` is documented in the guide and written by hand (spec assumption).

## `install(entry, target) -> Result<Changed>`

| Step | Guarantee |
|---|---|
| Read | Missing file → start from `{}` and create parent dirs. Unreadable → `Error::Io`. |
| Parse | `serde_json` with `preserve_order`. Invalid JSON or non-object root → `Error::Config { path, reason }`; **nothing is written**. `mcpServers` missing → created; present but not an object → `Error::Config`. |
| Merge | `mcpServers[entry.name] = {"command": .., "args": [..], "env": {..}}` (`args`/`env` always present, possibly empty). Other servers and all unrelated keys are untouched, in their original order. Existing entry equal → `Changed::Unchanged`, no write. Existing entry different → `Changed::Updated`. Absent → `Changed::Added`. |
| Serialise | Indent detected from the existing file (first line starting with spaces/tab after `{`; default two spaces), trailing newline preserved if the original had one (default: yes). |
| Write | `<dir>/.<file>.tmp-<pid>` → write → `fsync` → `rename` over the target. Existing file mode preserved (`0600` stays `0600`). |

## `uninstall(name, target) -> Result<Changed>`

Removes `mcpServers[name]` if present (`Removed`), otherwise `Unchanged` with no write. Never removes the `mcpServers` key or the file. Same parse/write rules.

## Files touched

Only the resolved target path and its temp sibling. No other file, no backups, no `~/.claude/settings.json`.

## Idempotency tests (`tests/install.rs`, tempdir `HOME`)

- `fixtures/claude.before.json` (servers `a`, `b`, unrelated keys, 2-space indent) + `install(x)` → equals `fixtures/claude.after.json` byte-for-byte; second `install(x)` → `Unchanged`, mtime unchanged.
- `uninstall(x)` → equals `claude.before.json` byte-for-byte.
- Missing file → created with `{"mcpServers": {"x": {..}}}\n`.
- `not json` → `Error::Config`, file bytes unchanged.
- Tab-indented file keeps tabs.

## `mk/mcp.mk`

Included by a server repo's `Makefile`:

```make
MCP_BIN     := dockerops-mcp      # required: binary and apps/<MCP_BIN> path
MCP_TARGETS ?= claude             # space-separated: claude gemini copilot
MCP_ARGS    ?=
MCP_ENV     ?=                    # K=V pairs
include mk/mcp.mk                 # copied or vendored from mbround18-shared
```

| Target | Runs |
|---|---|
| `help` | `## `-annotated target list (default goal) |
| `install` | `cargo install --path apps/$(MCP_BIN) --locked --force` then `mbr-mcp-install add $(MCP_BIN) --command $(MCP_BIN) $(foreach t,$(MCP_TARGETS),--targets $(t)) $(MCP_ARGS:%=--args %) $(MCP_ENV:%=--env %)` |
| `uninstall` | `mbr-mcp-install remove $(MCP_BIN) --targets ...` then `cargo uninstall $(MCP_BIN)` |
| `build` / `test` / `lint` / `fmt` / `fmt-check` / `check` / `clean` | dockerops Makefile verbatim (`check: fmt-check lint test`) |

If `mbr-mcp-install` is absent from `PATH`, `install`/`uninstall` print `install it with: cargo install --locked --git https://github.com/mbround18/mbround18-shared mbr-mcp-install --features cli` and exit 1 (never auto-install).
