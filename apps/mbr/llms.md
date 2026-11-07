## Purpose
The `mbr` binary: a project generator and toolchain doctor whose subcommands are also MCP tools (via `mbr-mcp-clap`). `mbr new NAME --kind KIND [--with CAP,...]` generates a project (`--dry-run`, `--force`, `--git`, `--pin-toolchain`, `--prefer-lts`, `--strict`, `--offline`, `--mbr-source crates-io|git|git=URL@TAG|path=DIR`, `--templates DIR`, `--date YYYY-MM-DD`, `--license mit|apache-2.0|bsd-3-clause`). `mbr add CAP [--dir D] [--dry-run]` turns on a capability. `mbr sync [--dir D] [--apply] [--take PATH]... [--adopt] [--templates DIR]` compares with today's templates. `mbr upgrade [--dir D] [--apply] [--prefer-lts]` moves `rust-version`, the `mbr-*` tags, the Node engine and `packageManager` to the system's versions, showing a unified diff. `mbr doctor [--json] [--strict] [--offline] [--rust-max-behind N]` reports each tool. `mbr mcp serve|install|uninstall` serves or registers it. Exit codes: 0 ok, 1 failure, 2 usage, 3 `--strict` with a toolchain warning.

## When not to use
- Do not use it to install or switch toolchains; it reports and targets versions only.
- Do not depend on it as a library: the reusable parts are `mbr-gen`, `mbr-toolchain` and `mbr-mcp-clap`.

## Features
- `integration`: enables `tests/generated.rs`, which generates every kind and runs its `make check` (`make test-integration`).

Generated CI runs through paws (`paws ci`/`paws run`/`paws docker`); `make ci` in a generated project runs the same pipeline locally, and `paws.toml` pins its toolchains.

## Environment
| Variable | Effect |
|---|---|
| `MBR_RUST_MAX_BEHIND` | `doctor --rust-max-behind` (default 3) |
| `XDG_CACHE_HOME` | release-data cache at `<cache>/mbr/feeds` |
| `CLAUDE_CONFIG_PATH` | config file `mcp install --target claude` edits |
| `MCP_READ_ONLY=1` | `mcp serve` lists only read-only tools (`doctor`) |

## Wiring example
```sh
mbr doctor --offline
mbr new roanoke --kind service --with postgres,nats,auth,k8s --dry-run
mbr new roanoke --kind service --with postgres,nats,auth,k8s && cd roanoke && make check
mbr add redis && mbr sync && mbr upgrade
mbr mcp install            # registers `mbr mcp serve` with Claude
```

## Test adapter
Tests drive the built binary (`env!("CARGO_BIN_EXE_mbr")`) in a temp dir with `--offline` and `--date`. `mbr-mcp-testkit::FakeBin` puts fake `rustc`/`cargo` on `PATH` for `doctor`; `StdioClient::spawn_command` drives `mbr mcp serve`; `CLAUDE_CONFIG_PATH` points `mcp install` at a temp file.
