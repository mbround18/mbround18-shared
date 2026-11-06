# Research: Project Generator, Clap-to-MCP Bridge and Toolchain Policy

Decisions for [plan.md](plan.md). Each entry: Decision, Rationale, Alternatives.

## R1. Dynamic tools in rmcp 3.8

- **Decision**: `ClapServer<C, H>` implements `rmcp::ServerHandler` by hand: `list_tools` returns
  the `Vec<Tool>` built once at startup from `C::command()`, `call_tool` looks the name up in a
  `BTreeMap<String, ToolSpec>`. No `#[tool_router]` macros.
- **Rationale**: the tool set is only known at runtime from the clap tree. `Tool::new(name,
  description, Arc<JsonObject>)` takes a schema object directly, and `ToolAnnotations` attach as a
  field, so the 011 `annotations` presets still apply.
- **Alternatives**: generating `#[tool]` methods with a proc macro (a second derive users must
  add, and it would restate what clap already knows); one generic `run(argv: Vec<String>)` tool
  (the model loses typed arguments, which is the point of the feature).

## R2. Mapping clap args to JSON Schema

- **Decision**: walk `Command::get_arguments()` per leaf, skipping `help`/`version` and hidden
  args. Mapping:

  | clap | JSON Schema |
  |---|---|
  | `ArgAction::SetTrue` | `boolean`, default `false` |
  | `ArgAction::SetFalse` | `boolean`, default `true` |
  | `ArgAction::Count` | `integer`, `minimum: 0` |
  | `ArgAction::Append` or `num_args` max > 1 | `array` of the item schema |
  | non-empty `get_possible_values()` (incl. `ValueEnum`, `bool` excluded) | `string` with `enum` (hidden values dropped) |
  | `value_parser` type id `u8/u16/u32/u64/usize` | `integer`, `minimum: 0` (and `maximum` for `u8`/`u16`) |
  | `i8/i16/i32/i64/isize` | `integer` (bounds for `i8`/`i16`) |
  | `f32/f64` | `number` |
  | `PathBuf` | `string`, `format: "path"` |
  | anything else | `string` |

  `required` comes from `is_required_set()` for args with no default. `default` is the first
  `get_default_values()` entry, typed by the mapping. `description` is `get_long_help()` or
  `get_help()`, with ` (env: X)` appended when `get_env()` is set. Property names are the arg
  id (`dry_run`), which is what clap derive uses for the field.
- **Rationale**: `ValueParser::type_id()` returns `AnyValueId`, which implements
  `PartialEq<TypeId>`, so the built-in parsers are recognisable without parsing help text.
- **Limitation (recorded as a deviation from FR-002)**: explicit `value_parser!(u32).range(1..=9)`
  bounds are not introspectable. clap's ranged parsers report their *output* type and keep the
  range private. Bounds therefore come from the type only. clap still enforces the range at
  parse time, and the rejection reaches the model as a tool error (FR-003).
- **Alternatives**: `clap_complete`'s value hints (no type information); rendering `--help` and
  parsing it (fragile).

## R3. argv construction and the env barrier (FR-003, FR-007)

- **Decision**: the argv is `[bin, globals..., path..., options..., positionals..., ("--", last...)]`.
  - Globals and options are emitted in definition order as `--long value`. A short-only arg
    becomes `-s value`. A boolean emits the flag only when the value differs from the default.
    A count emits the flag N times. An array emits the flag once per item, or the items in
    sequence for positionals.
  - Values are passed as separate argv elements, never joined, so no shell quoting is involved.
  - Unknown argument names are a tool error that lists the valid names.
- **Env barrier**: the parse uses the *patched* command, not `C::try_parse_from`.
  1. Build `C::command()`.
  2. Recursively `mut_args(|a| a.env(None))` on it and on every subcommand.
  3. Call `try_get_matches_from(argv)`, then `C::from_arg_matches`.

  This way an `env = "DATABASE_URL"` arg can never pick up the server's own environment.
  - The CLI path still uses `C::parse()`, so env keeps working for people.
  - Spec scenario 2 says `Cli::try_parse_from` succeeds. It does for the same argv; the
    bridge's own parse is the env-stripped equivalent.
- **Alternatives**:
  - Clearing the process env in a subprocess. In-process mode cannot do that, and
    subprocess mode keeps `PATH` and similar.
  - Forbidding `env` args (too restrictive).

## R4. Handler shape and Output (FR-004)

- **Decision**:
  - `trait Handler<C>: Send + Sync + 'static { fn run(&self, cli: C, out: &mut Output) -> impl Future<Output = HandlerResult> + Send; }`
    - `HandlerResult = Result<(), Box<dyn Error + Send + Sync>>`.
    - A blanket impl covers async closures `F: Fn(C, &mut Output) -> Fut`. Since closures cannot
      return a future that borrows `out`, the blanket impl is for `AsyncFn` (Rust 2024 async
      closures, stable since 1.85).
    - `sync_handler(|cli, out| ..)` adapts plain functions.
  - `Output` is a `Vec<u8>` text buffer implementing `io::Write`, plus
    `set_structured(serde_json::Value)`.
    - `Output::stdout()` is the CLI-mode variant, which writes through to stdout.
    - In MCP mode the buffer becomes the text content, cut to the 011 `Budget` with its footer,
      and the structured value becomes `structuredContent`.
- **Rationale**: one handler serves both `main()` and MCP, so the CLI and the tool cannot drift.
  The library exposes no `anyhow` (constitution III), but binaries can return `anyhow::Error`
  through `?` because it converts into the boxed error.
- **Subprocess mode**: `Mode::Subprocess { timeout }` re-executes `current_exe()` with the argv
  through `mbr-mcp-runner`'s `CommandRunner`.
  - stdout becomes the text result; stderr is appended on failure.
  - The env barrier still applies: the child gets `env_clear()` plus `PATH`, `HOME` and `LANG`.
  - Use it for handlers that print with `println!`, which would corrupt the stdio channel in
    process. This is documented.
- **Alternatives**: `Fn(C) -> String` (no structured output, no streaming writes); always
  subprocess (slower, and handlers lose shared state).

## R5. Annotations, read-only and confirm (FR-005)

- **Decision**:
  - `Bridge::annotate("db migrate", Annotations::destructive())` accepts a path written with
    spaces or underscores.
  - A tool that is destructive and not opted out gains a `confirm: boolean` property, which is
    removed before argv is built.
    - A call without `confirm: true` gets the 011 `require_confirm` refusal text.
  - With `--read-only`, only tools annotated read-only are listed. Calling any other tool
    returns `ReadOnly(true).ensure_writable(verb)`'s error.
  - Unannotated tools count as *not* read-only (safe default).
  - An annotation naming a path that does not exist fails `Bridge::new` with that path named.
- **Alternatives**: inferring read-only from names (`list`, `show`); too magical.

## R6. `McpArgs` and installation (FR-006, US5)

- **Decision**:
  - `#[derive(Subcommand)] enum McpArgs { Serve(ServeArgs), Install(InstallArgs), Uninstall(InstallArgs) }`.
    - `ServeArgs` flattens `mbr_mcp_core::CommonCli`.
    - `InstallArgs { --target claude|gemini|copilot (repeatable, default claude), --name }`.
  - The bridge finds the subcommand that holds `McpArgs` by its `serve` / `install` /
    `uninstall` children and excludes it from the tool list. The install entry's `args` is that
    subcommand's path plus `serve` (`["mcp", "serve"]`).
    - `command` is `std::env::current_exe()`, canonicalised.
    - `name` defaults to the binary name.
  - `mbr_mcp_clap::serve::<C, H>(args, handler)` dispatches all three.
  - Wiring is one variant (`Mcp(McpArgs)`), one match arm, and one dependency line (SC-002).
- **Alternatives**: a `#[mcp]` attribute; requiring a fixed `mcp` name (the scan is cheap and
  allows nesting).

## R7. Release data: endoflife.date plus GitHub releases (deviation from FR-008 adapters)

- **Decision**: two network adapters, one normalised model.
  - `EndOfLifeFeed` (`https://endoflife.date/api/v1/products/<p>`) for `nodejs`, `rust`,
    `pnpm`, `postgresql`, `kubernetes` and `docker-engine`.
    - Checked 2026-11-06, its schema 1.2.1 gives per line: `name`, `isLts`, `ltsFrom`, `isEol`,
      `eolFrom`, `isMaintained` and `latest.name`.
    - Node 26 is LTS until 2029-04-30, Node 25 is EOL 2026-06-01, Rust 1.99 is latest with
      1.98 EOL on 2026-10-01, pnpm 12 is current, Postgres 18 is current, Kubernetes 1.37 is
      current.
  - `GithubReleasesFeed` (latest non-prerelease tag) for `nats-io/natscli`, `getsops/sops`,
    `kubernetes-sigs/kustomize` (tag prefix `kustomize/`) and `yannh/kubeconform`. These return
    404 on endoflife.date.
- **Rationale**: the spec named a Node-specific feed (`dist/index.json` plus the schedule) and a
  Rust channel-manifest feed. endoflife.date carries the same facts for six tools in one schema,
  so one HTTP adapter and one fixture format replace three. This is recorded as a deviation from
  the adapters FR-008 names; the port (`ReleaseFeed`) and `CachedFeed`/`EmbeddedFeed` are as
  specified.
- **Fetch feature**: `fetch` adds `reqwest` (workspace: 0.13, rustls) and `tokio`.
  - The default build is offline: embedded snapshot plus cache.
  - `make feeds` runs `cargo run -p mbr-toolchain --features fetch --example refresh-feeds`, which
    writes `crates/mbr-toolchain/feeds/*.json` in the normalised form with a `fetched` date.
  - No test touches the network (FR-011, SC-005); adapters are tested against committed raw
    fixtures with `wiremock`.
- **Cache**:
  - Location: `$XDG_CACHE_HOME/mbr/feeds/<tool>.json`, resolved with `etcetera` 0.11
    (registry-cached).
  - TTL is 24 h, measured on an injected clock.
  - A corrupt cache entry counts as a miss and is logged. It is not an error.

## R8. Version parsing

- **Decision**:
  - `Version { major, minor: Option, patch: Option }` with a tolerant parser: the first token
    matching `v?\d+(\.\d+){0,2}` after the tool's known prefix. No `semver` crate is needed;
    tools print non-semver strings.
  - Detection argv per tool: `rustc --version`, `cargo --version`, `node --version`,
    `pnpm --version`, `docker --version`, `kubectl version --client`, `kustomize version`,
    `kubeconform -v`, `sops --version`, `psql --version`, `nats --version`.
  - Every detection runs through `mbr-mcp-runner`'s `CommandRunner` with a 2 s timeout.
    - Spawn failure (ENOENT) → `Missing`.
    - Timeout or unparseable output → `Unknown`.
- **Alternatives**: `semver::Version::parse` (rejects `1.99`, `v26.13.0`, `18.1`).

## R9. Policy table (FR-010)

| Tool | Feed | Policy | Warns when |
|---|---|---|---|
| node | eol:nodejs | `Lts` | line not LTS (`NotLts { newest_lts }`), or EOL (`EndOfLife { since }`) |
| postgres (`psql`) | eol:postgresql | `Supported` | line EOL |
| kubectl | eol:kubernetes | `Supported` | line EOL |
| docker | eol:docker-engine | `Supported` | line EOL |
| rustc, cargo | eol:rust | `LatestStable { max_behind: 3 }` | ≥ 3 minor releases behind latest |
| pnpm | eol:pnpm | `LatestMajor` | major older than latest, or EOL |
| nats, sops, kustomize, kubeconform | github | `LatestMajor` | major older than latest |

- `Maintenance { until }` applies to an LTS line past its active-support date (`eoasFrom`) and
  before its EOL.
- `max_behind` is configurable with `--rust-max-behind` / `MBR_RUST_MAX_BEHIND` (assumption in
  spec; default 3).
- Decision is `today` against `eolFrom`, with `today` from an injected `Clock`. Tests use
  `mbr-testkit`'s `Clock` via a small local trait so the crate does not depend on the testkit.
- `resolve(tool, prefer_lts)` returns `Choice { version, source, warnings }`:
  - Use the system version.
  - If `prefer_lts` is set and the system line is not LTS, use the newest LTS line instead, and
    add a warning that the system does not satisfy it.
  - If the status is EOL and `--strict` is set, fail.

## R10. Templates: minijinja, embedded, with a manifest

- **Decision**: `crates/mbr-gen/templates/` holds the template set, embedded with
  `include_dir` 0.7. `--templates DIR` replaces the embedded set for template development.
  - `templates/set.toml` lists every file:
    `[[file]] src = "service/apps/{{name}}/Cargo.toml.j2"`, `dest = "apps/{{name}}/Cargo.toml"`,
    `when = "kind == 'service' and 'postgres' in with"`, `owner = "generator" | "user"`.
  - `when` and `dest` are minijinja expressions over the context: `name`, `snake`, `kind`,
    `with`, `license`, `versions.*`, `mbr.*`, `date`.
  - Files without `.j2` are copied byte for byte.
  - The renderer is configured with `undefined = strict`, `keep_trailing_newline = true` and
    `trim_blocks`/`lstrip_blocks`.
- **Determinism**:
  - The context is a `BTreeMap`.
  - The plan is sorted by `dest`.
  - Nothing reads time except `--date` (default today, recorded in `mbr.toml` and used only in
    `LICENSE`).
  - Golden snapshots use a fixed date.
- **Drift with repo `templates/`**: files that take no variables are byte-identical copies. These
  are the k8s base pieces, `templates/k8s/README.md` and the CI workflow. A test
  (`tests/shared_templates.rs`) asserts byte equality with `../../templates/` so a change to one
  fails until both match. The parameterised ones (Dockerfile, `kustomization.yaml`) are ported
  to `.j2` and covered by goldens.
- **Alternatives**: `tera` (heavier, not cached); `include_str!` per file in Rust (FR-013 asks
  for readable files); `cargo-generate` (a separate tool, no ownership tracking).

## R11. `mbr.toml` and ownership (FR-015)

- **Decision**:
  - `mbr.toml` holds `[project] name, kind, with = [...], license, template_set = "<crate
    version>+<set revision>", mbr_source`, `[versions] rust, node, pnpm`, and
    `[files] "<path>" = "sha256:<hex>"` for generator-owned files only.
  - It is serialised with `toml` from `BTreeMap`s, so key order is stable.
  - Classification against a fresh render:

    | State | Meaning |
    |---|---|
    | `unchanged` | disk == new render |
    | `update` | disk == recorded hash != new render |
    | `conflict` | disk != recorded hash, and disk != new render |
    | `new` | in the render, not on disk |
    | `user` | owner = user, or not recorded |

  - `--apply` writes `update` and `new`. `--take PATH` (repeatable) also writes the named
    `conflict` or `user` files.
  - `sync --adopt` writes `mbr.toml` with the current hashes and touches nothing else.
- **Alternatives**: three-way merge (out of scope; conflict review is what the spec asks for).

## R12. Dependency source for generated projects (FR-014 `--mbr-source`)

- **Decision**:
  - `git` (default until the first crates.io publish):
    `{ git = "https://github.com/mbround18/mbround18-shared", tag = "v<workspace version>" }`.
  - `path=DIR`: `{ path = "<DIR>/crates/<crate>" }`, used by the integration tests.
  - `crates-io`: `"<version>"`.
  - The generated root `Cargo.toml` puts these in `[workspace.dependencies]` once, so members
    write `mbr-server = { workspace = true }`.
- **Alternatives**: `[patch]` sections (harder for an agent to read and edit).

## R13. Capability wiring and compatibility

- **Decision**: capabilities are template fragments plus `when` guards. Compatibility rules are
  checked before any write:
  - `web`, `auth`, `graphql`, `postgres`, `mongo`, `redis`, `nats` and `outbox` need a kind with
    a server (`service` or `web`). `mcp` and `operator` kinds accept only `otel`, `k8s` and
    `nats`.
  - `outbox` implies `postgres` and `nats`.
  - `--kind web` is `service` plus `web`.
  - `lib` accepts none.
  - A violation names the capability, the kind and the allowed set.
- Each capability's Rust wiring is copied from the crate's own `llms.md` wiring example, which
  already compiles as a doctest. When those examples change, the generated-project integration
  test (R14) is the check.

## R14. Proving generated projects build (FR-016)

- **Decision**: `apps/mbr/tests/generated.rs` holds `#[ignore]` tests behind the `integration`
  feature (run by `make test-integration`).
  - Each kind, plus `service --with postgres,nats,auth,web,k8s,otel,graphql,flags`, is generated
    with `--mbr-source path=<repo> --offline` into a temp dir.
  - Each project then runs `cargo check`, `cargo clippy --all-targets -- -D warnings` and
    `cargo test` with a shared `CARGO_TARGET_DIR` under `target/mbr-gen-it`. The shared dir keeps
    dependencies compiled once.
  - `web` adds `pnpm install --offline --ignore-scripts` and `pnpm -r build`, skipped with a note
    when the pnpm store is cold, as 012's `bindings_mk` test does.
- **Default `cargo test`**: golden tree and file snapshots for every kind
  (`MBR_UPDATE_SNAPSHOTS=1` to bless, reusing 011's env name).

## R15. `--git` initial commit

- **Decision**:
  - `git init -b main`, `git add -A`, then `git commit -m "chore: generated by mbr <version>"`
    through the runner.
  - It passes no signing flags, so the user's `commit.gpgsign` applies. It never passes
    `--no-gpg-sign`.
  - If the commit fails (for example a locked key), the files stay. The error is shown with the
    hint `commit manually once the key is unlocked`.
- **Rationale**: the user's rules forbid unsigned fallbacks and writing git config.
