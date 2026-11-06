# Contract: the `mbr` CLI

Every subcommand is also an MCP tool via `mbr-mcp-clap` (`mbr mcp serve`).

| Command | Tool | Annotation |
|---|---|---|
| `mbr new <name> [--dir D] --kind K [--with C,..] [--license L] [--dry-run] [--force] [--git] [--pin-toolchain] [--prefer-lts] [--strict] [--offline] [--mbr-source S] [--templates DIR] [--date YYYY-MM-DD]` | `new` | not read-only |
| `mbr add <capability> [--dir D] [--dry-run] [--offline]` | `add` | not read-only |
| `mbr sync [--dir D] [--apply] [--take PATH]... [--adopt] [--templates DIR]` | `sync` | not read-only (read-only in effect without `--apply`) |
| `mbr upgrade [--dir D] [--apply] [--prefer-lts] [--offline]` | `upgrade` | not read-only |
| `mbr doctor [--strict] [--offline] [--json] [--rust-max-behind N]` | `doctor` | read-only, idempotent |
| `mbr mcp serve\|install\|uninstall` | — | — |

- `--dir` defaults to `./<name>` for `new`, `.` otherwise. Over MCP, the caller passes `dir`
  explicitly (`cwd` of the server is not assumed).
- Exit codes: 0 ok; 1 failure; 2 usage (clap); 3 `--strict` warnings present.
- `new` output: the file plan (`create  Cargo.toml  1.2 KiB`), the toolchain choices with any
  warnings, then `next: cd roanoke && make check`. Structured output:
  `{ "files": [...], "warnings": [...], "next": [...] }`.
- `sync` output: one line per non-`unchanged` file, `update|conflict|new|user  <path>`, then
  `0 changes` or `N changes (run with --apply)`.
- `doctor --json` prints `[{"tool","version","status","message","source"}]`.

## Generated layout (`--kind service`, no capabilities)

```
roanoke/
  Cargo.toml                 workspace, edition 2024, rust-version = <system rustc>
  apps/roanoke/{Cargo.toml,src/main.rs}       thin mbr-server binary
  crates/roanoke-core/{Cargo.toml,src/lib.rs} domain crate, no infra deps
  Makefile                   build (depends on gc), check, test, lint, fmt, gc, docker
  Dockerfile                 multi-stage, cargo-chef; static assets from --static-dir when web
  compose.yaml               only when a capability needs a service; restart: ${RESTART_POLICY:-no}
  .github/workflows/ci.yml
  deploy/k8s/                when k8s
  clippy.toml deny.toml rustfmt.toml .gitignore
  LICENSE README.md CONTRIBUTING.md docs/guides/README.md
  mbr.toml
  rust-toolchain.toml        only with --pin-toolchain
```
