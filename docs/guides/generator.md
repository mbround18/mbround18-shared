# Generating projects with `mbr`

`mbr` writes a new Rust project already wired to the `mbr-*` crates, keeps it in step with the
templates as they improve, and reports whether the toolchain on the machine is still supported.
Every subcommand is also an MCP tool, so an assistant can drive it.

- [Install](#install)
- [Kinds and capabilities](#kinds-and-capabilities)
- [Toolchain policy](#toolchain-policy)
- [Ownership: sync, add, upgrade](#ownership-sync-add-upgrade)
- [Registering `mbr` with an assistant](#registering-mbr-with-an-assistant)
- [Wiring `mbr-mcp-clap` into your own CLI](#wiring-mbr-mcp-clap-into-your-own-cli)

## Install

```sh
cargo install --locked --git https://github.com/mbround18/mbround18-shared --tag v0.6.1 mbr
# or, from a checkout of this repo:
cargo run -p mbr -- --help
```

The default build makes no network calls. Release data comes from a 24 h cache in
`$XDG_CACHE_HOME/mbr/feeds`, then from a snapshot compiled into the binary. Pass `--offline`
to skip the cache refresh.

## Kinds and capabilities

```sh
mbr new roanoke --kind service --with postgres,nats,auth,k8s --dry-run
mbr new roanoke --kind service --with postgres,nats,auth,k8s
cd roanoke && make check
```

`--dry-run` prints the file plan and writes nothing. `--date YYYY-MM-DD` makes the output
reproducible, `--git` runs `git init` and makes a first commit signed per your git config, and
`--mbr-source crates-io|git|git=URL@TAG|path=DIR` says where the `mbr-*` crates come from.

| Kind | Generates | Accepts `--with` |
|---|---|---|
| `service` | thin axum binary on `mbr-server` plus a domain crate, `Dockerfile` | all |
| `web` | `service` plus a pnpm workspace with a React + Vite app (`web` is implied) | all |
| `lib` | one library crate | none |
| `cli` | a clap CLI that is also an MCP server (`mbr-mcp-clap`) | `otel` |
| `mcp` | a stdio MCP server (`mbr-mcp-core`) | `nats`, `k8s`, `otel` |
| `operator` | an `mbr-kube` controller with a `crd` subcommand and `deploy/k8s` | `nats`, `k8s`, `otel` |

| Capability | Wires in |
|---|---|
| `postgres` | `mbr-store-postgres`, a `migrations/` directory, a compose `postgres` service |
| `mongo` | `mbr-store-mongo`, a compose `mongo` service |
| `redis` | `mbr-cache-redis`, a compose `redis` service |
| `nats` | `mbr-events-nats` (JetStream), a compose `nats` service |
| `outbox` | the `mbr-events-outbox` relay; implies `postgres` and `nats` |
| `auth` | `mbr-auth-axum` with OIDC login |
| `web` | a pnpm workspace with a React + Vite app, served from `--static-dir` |
| `k8s` | a Kustomize base in `deploy/k8s` (see [kubernetes.md](kubernetes.md)) |
| `otel` | OTLP export from `mbr-telemetry` |
| `mcp` | MCP over streamable HTTP (`mbr-mcp-http`) |
| `graphql` | GraphQL at `/graphql` (`mbr-graphql-axum`) |
| `flags` | runtime feature flags (`mbr-flags`) |

A capability the kind does not accept is an error that lists the ones it does. Names are
lower-case, start with a letter, use only `a-z`, `0-9`, `-` and `_`, and are not Rust keywords.

## Toolchain policy

`mbr new` and `mbr upgrade` target the versions installed on the machine. `mbr doctor` prints
one row per tool, with its version, where the release data came from, and a verdict:

| Tool | Policy | Warns when |
|---|---|---|
| node | LTS | the line is not LTS today, or is end of life |
| rustc, cargo | latest stable | 3 or more minor releases behind stable (`--rust-max-behind`, `MBR_RUST_MAX_BEHIND`) |
| pnpm | latest major | a major behind the newest |
| docker, kubectl, psql, others | supported | past the line's end-of-life date |

- Rust has no LTS, so "supported" means close to the latest stable.
- A missing `rustc` or `cargo` is a warning. Other missing tools are reported with an install
  hint but never warn.
- `--prefer-lts` targets the newest LTS line instead of a non-LTS or end-of-life system version,
  and says why.
- `--strict` turns any warning into exit code 3. Other failures exit 1; usage errors exit 2.
- `mbr doctor --json` prints the same rows as JSON.

## CI

Generated projects run CI through [paws](https://github.com/mbround18/paws), which runs each
step in a Dagger container. `.github/workflows/ci.yml` installs it with
`mbround18/paws/actions/paws-up` and runs:

| Job | Command | When |
|---|---|---|
| `check` | `paws run --toolchain rust -- make fmt-check lint test` (clippy `-D warnings` on all targets, tests and doctests) | always |
| `web` | `paws ci --toolchain node` (pnpm install, build, test, lint) | with `web` |
| `deny` | `paws run --toolchain rust … -- cargo deny check` | always |
| `image` | `paws docker --image <name>` | pull requests, for kinds with a binary |

`make ci` runs the same pipeline on your machine; `make check` runs fmt, clippy and tests on the
host without containers. Toolchain versions for paws come from `paws.toml` (`rust-toolchain.toml`
takes precedence for Rust), and `mbr sync --apply` moves both after an `mbr upgrade`. The
`image` job only proves the image builds; publishing is not set up. The Makefile uses
`sccache` as `RUSTC_WRAPPER` when it is on `PATH` (install it yourself; nothing installs it).

## Ownership: sync, add, upgrade

`mbr.toml` at the project root records the kind, the capabilities, the template set revision,
and a hash of every file the generator owns. Files are either:

- **generator-owned** (Makefile, CI, `paws.toml`, Dockerfile, compose, `deploy/k8s`, …): `mbr sync` keeps
  them in step with the templates, as long as you have not edited them;
- **user-owned** (`Cargo.toml`, `src/`, …): written once, then yours.

`mbr sync` compares the project with what this `mbr` renders today and prints one line per
difference. Nothing is written without `--apply`.

| Action | Meaning | With `--apply` |
|---|---|---|
| `update` | generator-owned, unedited, template changed | written |
| `new` | a file the templates now produce | written |
| `conflict` | generator-owned and edited locally, differs from the render | kept; `--take PATH` replaces it |
| `user` | user-owned (or not in `mbr.toml`), differs from the render | kept; `--take PATH` replaces it |

- `mbr sync --templates DIR` renders from a template directory instead of the built-in set.
- `mbr sync --adopt` records the hashes of the files as they are now, for a project generated
  before `mbr.toml` existed or after hand edits you want to keep.

`mbr add CAPABILITY` turns on a capability in an existing project: it adds the new files and
`edit` actions that merge into `Cargo.toml` and `compose.yaml` (keys and services added, none removed). A
shared file you have edited is kept, with a hint to merge by hand or `--take` it. `--dry-run`
prints the plan.

`mbr upgrade` moves `rust-version`, the `mbr-*` crate tags, the Node engine and
`packageManager` to the system's versions (`--prefer-lts` as above), prints a unified diff,
and writes it with `--apply`. Run `mbr sync --apply` afterwards to pick up template changes.

## Registering `mbr` with an assistant

```sh
mbr mcp install                      # Claude (CLAUDE_CONFIG_PATH overrides the config path)
mbr mcp install --target gemini --target copilot
mbr mcp uninstall
```

`install` adds `mbr mcp serve` under `mcpServers` and is idempotent: a second run prints
`unchanged`. The tools are `new`, `add`, `sync`, `upgrade` and `doctor`; `doctor` is annotated
read-only. With `MCP_READ_ONLY=1` only read-only tools are listed.

## Wiring `mbr-mcp-clap` into your own CLI

Any clap CLI can do what `mbr` does: add an `Mcp(McpArgs)` subcommand and hand the parsed
command to `serve`. Each visible leaf subcommand becomes a tool whose JSON Schema comes from
its clap arguments.

```rust
#[derive(clap::Subcommand)]
enum Cmd {
    /// Apply pending migrations.
    Migrate { #[arg(long)] steps: Option<u32> },
    #[command(subcommand)]
    Mcp(mbr_mcp_clap::McpArgs),
}

let cli = Cli::parse();
if let Cmd::Mcp(args) = cli.cmd {
    return Ok(mbr_mcp_clap::serve::<Cli, _>(args, run).await?);
}
run(cli, &mut mbr_mcp_clap::Output::stdout()).await?;
```

Handlers write to `Output` rather than `println!`, so the same code serves the terminal and
MCP. Annotate read-only and destructive tools with `Bridge::annotate`; a destructive tool needs
`confirm: true`. The full mapping is in
[`crates/mbr-mcp-clap/llms.md`](../../crates/mbr-mcp-clap/llms.md) and the contract in
[`specs/013-project-generator/contracts/mcp-clap.md`](../../specs/013-project-generator/contracts/mcp-clap.md).
