# Data Model: 013 Project Generator

Public types per crate. These are signatures, not bodies; see [research.md](research.md) for the
reasons.

## mbr-toolchain

| Type | Fields / variants | Notes |
|---|---|---|
| `Tool` | `Rustc, Cargo, Node, Pnpm, Docker, Kubectl, Kustomize, Kubeconform, Sops, Psql, Nats` | `ALL`, `program()`, `version_args()`, `feed_key()`, `optional()`, `used_by()`, `install_hint()`; `FromStr`/`Display` lower-case |
| `Version` | `major: u64, minor: Option<u64>, patch: Option<u64>` | `parse_loose(&str) -> Option<Self>`, `line(&self, LineShape)` → `"26"` or `"1.99"`; `Ord`; `Display` |
| `Line` | `name: String, lts: bool, lts_from: Option<Date>, active_until: Option<Date>, eol: Option<Date>, latest: Option<Version>` | one release line (`"26"`, `"1.99"`) |
| `Releases` | `tool: String, source: FeedSource, fetched: Date, lines: Vec<Line>` | newest line first; serialised as the embedded/cache JSON |
| `FeedSource` | `Network, Cache { age: Duration }, Embedded { date: Date }` | reported by every result (FR-011) |
| `ReleaseFeed` (trait) | `fn releases(&self, tool: Tool) -> impl Future<Output = Result<Releases>> + Send` | port; adapters below |
| `EmbeddedFeed` | — | `include_str!` of `feeds/*.json` |
| `CachedFeed<F>` | `inner: F, dir: PathBuf, ttl: Duration, clock` | read-through; corrupt entry = miss |
| `EndOfLifeFeed`, `GithubReleasesFeed` | `base_url`, `http` | feature `fetch` |
| `FallbackFeed<A, B>` | — | network → cache → embedded chain used by `mbr doctor` |
| `Policy` | `Lts, Supported, LatestStable { max_behind: u32 }, LatestMajor` | `Policy::for_tool(Tool)` |
| `Status` | `Supported { note }, Maintenance { until }, NotLts { newest_lts }, Behind { releases, latest }, EndOfLife { since }, Unknown { reason }, Missing` | `is_warning()`, `Display` gives the spec's wording |
| `Detected` | `tool, version: Option<Version>, raw: String` | output of `detect` |
| `Report` | `tool, version, status, source` | one `mbr doctor` row; `Serialize` |
| `Choice` | `version: Version, source: ChoiceSource { System, Lts }, warnings: Vec<String>` | `resolve` output |
| `Clock` (trait) | `fn today(&self) -> Date` | `SystemClock`; tests pass a fixed date |

Functions: `detect(tool, &impl CommandRunner) -> Result<Detected>`, `judge(&Detected,
&Releases, Policy, today) -> Status`, `resolve(&Detected, &Releases, ResolveOptions { prefer_lts,
strict }) -> Result<Choice>`, `doctor(&[Tool], runner, feed, clock) -> Vec<Report>`.

Errors (`#[non_exhaustive] enum Error`): `Feed { tool, reason }`, `Parse { tool, input }`,
`Strict { tool, status }`, `Io`.

## mbr-mcp-clap

| Type | Fields | Notes |
|---|---|---|
| `Bridge<C>` | `tools: BTreeMap<String, ToolSpec>, mcp_path: Vec<String>, bin: String` | `Bridge::<C>::new()?`, `.annotate(path, Annotations)?`, `.mode(Mode)`, `.tools()` |
| `ToolSpec` | `name, path: Vec<String>, about, args: Vec<ArgSpec>, annotations` | |
| `ArgSpec` | `id, long: Option<String>, short: Option<char>, kind: ArgKind, required, default: Option<Value>, global, last, positional_index: Option<usize>, possible: Vec<String>, help, env: Option<String>` | |
| `ArgKind` | `Flag { default: bool }, Count, Value(ValueType), Many(ValueType)` | |
| `ValueType` | `String, Path, Integer { min, max }, Number, Enum(Vec<String>)` | |
| `Annotations` | `read_only, destructive, idempotent, confirm: bool` | presets `read_only()`, `destructive()`, `idempotent()`; `.without_confirm()` |
| `Mode` | `InProcess, Subprocess { timeout: Duration }` | default `InProcess` |
| `Handler<C>` (trait) | `fn run(&self, cli: C, out: &mut Output) -> impl Future<Output = HandlerResult> + Send` | blanket for `AsyncFn`; `sync_handler(f)` |
| `Output` | text buffer, `structured: Option<Value>`, `sink: Buffer \| Stdout` | `io::Write`; `set_structured`; `Output::stdout()`, `Output::buffer()` |
| `McpArgs` | `Serve(ServeArgs), Install(InstallArgs), Uninstall(InstallArgs)` | `clap::Subcommand` |
| `ClapServer<C, H>` | `bridge, handler, budget default, read_only` | `rmcp::ServerHandler` |

Functions: `serve::<C, H>(args: McpArgs, handler: H) -> Result<()>`, `argv_for(&ToolSpec,
&JsonObject) -> Result<Vec<String>>` (public for tests), `parse_without_env::<C>(argv) ->
Result<C, clap::Error>`.

Errors: `Collision { name, a, b }`, `UnknownPath(String)`, `Args(String)` (unknown/ill-typed
argument → tool error), `Install(mbr_mcp_install::Error)`, `Serve(mbr_mcp_core::Error)`.

## mbr-gen

| Type | Fields | Notes |
|---|---|---|
| `Kind` | `Service, Lib, Cli, Operator, Mcp, Web` | `clap::ValueEnum` |
| `Capability` | `Postgres, Mongo, Redis, Nats, Outbox, Auth, Web, K8s, Otel, Mcp, Graphql, Flags` | `ValueEnum`; `implies()`; `allowed_for(Kind)` |
| `License` | `Mit, Apache2, Bsd3` | |
| `MbrSource` | `CratesIo, Git { url, tag }, Path(PathBuf)` | `FromStr` for `crates-io \| git \| path=DIR` |
| `ProjectSpec` | `name, kind, with: BTreeSet<Capability>, license, versions: Versions, mbr: MbrSource, date` | validated: crate-name rules (FR edge case), capability compatibility (R13) |
| `Versions` | `rust: Version, node: Option<Version>, pnpm: Option<Version>` | from `mbr-toolchain::resolve` |
| `TemplateSet` | `files: Vec<TemplateFile>, revision: u32, source: Embedded \| Dir(PathBuf)` | parsed `set.toml` |
| `TemplateFile` | `src, dest (expr), when (expr), owner: Owner` | |
| `Owner` | `Generator, User` | |
| `Rendered` | `dest: Utf8 path, bytes, owner` | |
| `FilePlan` | `Vec<PlannedFile { path, action, owner, size }>` sorted by path | `Display` table for `--dry-run` |
| `Action` | `Create, Overwrite, Unchanged, Update, Conflict, User` | |
| `Manifest` (`mbr.toml`) | `project: ProjectSection, versions: Versions, files: BTreeMap<String, String>` | `load(dir)`, `save(dir)` |
| `Capability` add plan | `Edit { path, toml_edit ops }` | `mbr add` edits `Cargo.toml` with `toml_edit` to keep formatting |

Functions: `render(&TemplateSet, &ProjectSpec) -> Result<Vec<Rendered>>`, `plan_new(dir,
&[Rendered], force) -> Result<FilePlan>`, `plan_sync(dir, &Manifest, &[Rendered]) -> FilePlan`,
`apply(dir, &FilePlan, &[Rendered], take: &[PathBuf]) -> Result<Manifest>`.

## State transitions: owned file during `sync`

```
            render == disk                      render != disk
recorded == disk   unchanged                    update   (--apply writes)
recorded != disk   unchanged (record refreshed) conflict (--take PATH writes)
not recorded       user                         user     (--take PATH writes)
missing on disk    —                            new      (--apply writes)
```
