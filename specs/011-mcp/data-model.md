# Data Model: MCP Server Toolkit

Public types and traits by crate. All error enums are `#[non_exhaustive]`, derive `thiserror::Error`
and `Debug`, and each crate exports `pub type Result<T, E = Error> = std::result::Result<T, E>`.

## mbr-mcp-core

### CommonArgs (trait) / CommonCli / `common_cli!`
- `trait CommonArgs { fn log(&self) -> &str; fn max_bytes(&self) -> Option<usize>; fn read_only(&self) -> bool; fn max_bytes_or(&self, defaults: ServerDefaults) -> usize }` (`max_bytes_or` clamps to `MAX_MAX_BYTES`, warns on clamp).
- `CommonCli { log: String /* default "info" */, max_bytes: Option<usize>, read_only: bool }` — `clap::Args`, env `MCP_LOG`, `MCP_MAX_BYTES`, `MCP_READ_ONLY`.
- `common_cli!(prefix = "LIT")` — generates the same struct named `CommonCli` in the calling module with env `LIT_LOG`, `LIT_MAX_BYTES`, `LIT_READ_ONLY`; optional `name = Ident` to rename.
- `ServerDefaults { max_bytes: usize }` (`Copy`, `const fn new(max_bytes)`).

### bootstrap
- `async fn serve_stdio<S: ServerHandler>(server: S, common: &impl CommonArgs) -> Result<()>`
- `fn init_stderr_tracing(filter: &str)` — idempotent; invalid filter falls back to `info` with a `warn!`.

### result
- `trait Rendered { fn text(&self) -> String; fn structured(&self) -> Option<serde_json::Value> }`
- `fn failed(err: impl Display) -> CallToolResult`
- `fn with_structured<T: Serialize + ?Sized>(text: String, value: &T) -> CallToolResult`
- `fn respond<O: Rendered, E: Display>(r: Result<O, E>) -> Result<CallToolResult, ErrorData>`
- `fn internal(err: impl Display) -> ErrorData` (gitops' `internal`; protocol-level failure)

### info
- `fn server_info(name: &str, version: &str, instructions: &str) -> ServerInfo` (rmcp `ServerInfo` = `ServerConfig` alias in 3.x)
- `server_info!(INSTRUCTIONS)` — `server_info(env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"), INSTRUCTIONS)`

### schema
- `fn compact<S>(router: ToolRouter<S>) -> ToolRouter<S>`
- `fn compact_value(node: &mut serde_json::Value)`

### budget
- `const MAX_MAX_BYTES: usize = 400_000`
- `struct Budget { limit: usize, spent: usize, skipped: usize }` (not `Clone`)
  - `new(limit)`, `limit()`, `spent()`, `remaining()`, `skipped()`, `is_exhausted()`
  - `spend(n)`, `try_spend(n) -> bool`, `try_spend_str(&str) -> bool`, `note_skipped()`
  - `footer() -> Option<String>`
  - `resolve(requested: Option<usize>, default: usize) -> usize`

### text
- `human(bytes: u64) -> String`, `compact_count(n: usize) -> String`, `plural(n: usize, word: &str) -> String`, `elide(s: &str, max: usize) -> String`, `short_duration(d: Duration) -> String`, `parse_size(s: &str) -> Result<u64>`

### guard
- `struct ReadOnly(pub bool)` with `fn ensure_writable(&self, verb: &str) -> Result<()>`
- `fn require_confirm(confirm: bool, verb: &str, effect: &str, hint: &str) -> Result<()>`
- `const DEFAULT_CONFIRM_HINT: &str = "pass confirm: true to proceed"`
- `mod annotations { fn read_only() -> ToolAnnotations; fn destructive() -> ToolAnnotations; fn idempotent() -> ToolAnnotations }`

### params
- `#[derive(Debug, Default, Clone, Deserialize, JsonSchema)] #[serde(default)] struct CwdParam { pub cwd: Option<String> }`
- `#[derive(Debug, Default, Clone, Deserialize, JsonSchema)] #[serde(default)] struct EngineParams { pub cwd: Option<String>, pub timeout_seconds: Option<u64>, pub max_bytes: Option<usize> }`
  - `fn timeout_or(&self, default: Duration) -> Duration`
- `fn resolve_cwd(cwd: Option<&str>) -> Result<PathBuf>`

### testing
- `fn assert_all_tools_served<S: ServerHandler>(handler: &S, routers: &[&ToolRouter<S>])` — panics with the missing names (test helper).

### Error (mbr_mcp_core::Error)
| Variant | Display | Raised by |
|---|---|---|
| `ReadOnly { verb: String }` | `refused: {verb} is not allowed in read-only mode` | `ReadOnly::ensure_writable` |
| `NeedsConfirmation { verb, effect, hint: String }` | `refused: {verb} {effect}; {hint}` | `require_confirm` |
| `InvalidRequest { detail: String }` | `{detail}` | callers building bad-argument errors |
| `NotADirectory { path: PathBuf }` | `cwd `{path}` is not a directory` | `resolve_cwd` |
| `ParseSize { input: String }` | `cannot parse `{input}` as a size` | `text::parse_size` |
| `Transport(#[source] std::io::Error)` | `transport error: {0}` | `serve_stdio` |
| `Service(String)` | `server stopped: {0}` | `serve_stdio` (rmcp `ServiceError`/`InitializeError` to string) |

## mbr-mcp-runner

- `const DEFAULT_TIMEOUT: Duration = 30 s`
- `struct CommandOutput { pub status: Option<i32>, pub stdout: String, pub stderr: String, pub timed_out: bool }` (`Clone, Debug, PartialEq, Eq, Serialize`)
  - `ok() -> bool` (`status == Some(0) && !timed_out`), `value() -> Option<String>`, `stdout_lines() -> impl Iterator<Item=&str>`, `failure() -> String`
- `trait CommandRunner: Send + Sync { fn run(&self, cmd: tokio::process::Command, timeout: Duration, stdin: Option<&[u8]>) -> impl Future<Output = Result<CommandOutput>> + Send; }`
- `struct DynRunner(Arc<dyn ErasedRunner>)` implementing `CommandRunner`; `DynRunner::new(impl CommandRunner + 'static)`
- `struct SystemRunner` (`Default, Clone, Copy`)
- feature `testing`: `struct ScriptedRunner { replies: Vec<(ArgvMatcher, CommandOutput)>, calls: Mutex<Vec<Vec<String>>> }`
  - `new()`, `expect(matcher: impl Into<ArgvMatcher>, output: CommandOutput) -> Self`, `ok(argv, stdout) -> Self`, `failing(argv, status, stderr) -> Self`, `timing_out(argv) -> Self`, `calls() -> Vec<Vec<String>>`
  - `enum ArgvMatcher { Prefix(Vec<String>), Exact(Vec<String>) }`; `From<&[&str]>` / `From<Vec<String>>` = `Prefix`

### Error (mbr_mcp_runner::Error)
| Variant | Display |
|---|---|
| `Spawn { program: String, #[source] source: std::io::Error }` | `` `{program}` could not be run ({source}) `` |
| `Io(#[source] std::io::Error)` | `i/o error while running command: {0}` |

(Timeouts and non-zero exits are `Ok(CommandOutput)`, never `Err`.)

## mbr-mcp-http

- `struct HttpConfig { pub allowed_hosts: Vec<String>, pub allowed_origins: Vec<String>, pub body_limit: Option<usize>, allow_unauthenticated: bool }` + builder methods `allowed_hosts(..)`, `allowed_origins(..)`, `body_limit(..)`, `allow_unauthenticated()`; `Default` = loopback hosts, no origins, `Some(1 MiB)`, `false`.
- `struct MountTable<S> { config: HttpConfig, mounts: BTreeMap<String, ServiceFactory<S>>, layers: Layers }`
  - `new(config)`, `add(path: &str, factory: impl Fn() -> S + Send + Sync + 'static) -> Result<Self>`, `layers(Layers) -> Self`, `into_router() -> Result<axum::Router>`, `paths() -> impl Iterator<Item=&str>`
- `struct Layers { pub auth: Option<AuthLayer>, pub health: Option<axum::Router>, pub metadata: Option<axum::routing::MethodRouter>, pub body_limit: Option<usize> }` (`Default`)
- `type AuthLayer = tower::util::BoxCloneSyncServiceLayer<..>` (concrete alias; constructed by `layers::bearer_auth` or by the adopter)
- `fn layers::bearer_auth(expected: SecretString) -> AuthLayer`
- `fn bearer_from_parts(parts: &http::request::Parts) -> Option<SecretString>`
- `fn identity_from_context<T: Clone + Send + Sync + 'static>(ctx: &RequestContext<RoleServer>) -> Option<T>`
- `trait Tokens: Send + Sync { fn token(&self, ctx: &RequestContext<RoleServer>) -> Option<SecretString>; }`
  - `struct FixedToken(SecretString)`; `struct BearerFromRequest;`

### Error (mbr_mcp_http::Error)
| Variant | Display |
|---|---|
| `DuplicatePath(String)` | `MCP service already mounted at {0}` |
| `InvalidPath(String)` | `mount path `{0}` must start with '/' and contain no whitespace` |
| `AuthRequired` | `no auth layer configured; call HttpConfig::allow_unauthenticated() to serve MCP without credentials` |
| `Empty` | `mount table has no services` |

## mbr-mcp-testkit

- `pub const PROTOCOL_VERSION: &str = "2025-06-18"`
- `struct StdioClient { child: Child, stdin: ChildStdin, rx: Receiver<String>, next_id: u64, pub server_info: InitializeResult }`
  - `spawn(bin, cwd, env: &[(&str, &str)]) -> Result<Self>`, `request(method, params: Value) -> Result<Value>`, `notify(method, params) -> Result<()>`, `tools() -> Result<Vec<Tool>>`, `call(name, args: Value) -> Result<CallToolResult>`, `Drop` kills.
- `async fn duplex_client<S: ServerHandler + 'static>(server: S) -> Result<(RunningService<RoleClient, ()>, JoinHandle<()>)>`
- `struct FakeBin { dir: TempDir, name: String, replies: Vec<Reply> }`
  - `new(name)`, `reply_on(argv_prefix: &[&str], stdout: &str, status: i32) -> Self`, `reply_stderr(argv_prefix, stderr, status) -> Self`, `path_env() -> OsString`, `dir() -> &Path`, `calls() -> Vec<Vec<String>>`
- `fn assert_tools_advertised(client: &StdioClient, names: &[&str])`
- `fn assert_tools_match_snapshot(client: &StdioClient, path: impl AsRef<Path>)`

### Error (mbr_mcp_testkit::Error)
| Variant | Display |
|---|---|
| `Spawn { bin: PathBuf, #[source] source: std::io::Error }` | `cannot spawn {bin}: {source}` |
| `Protocol(String)` | `protocol error: {0}` |
| `Timeout { method: String }` | `no response to {method} within 10s` |
| `Rpc { code: i64, message: String }` | `json-rpc error {code}: {message}` |
| `Io(#[source] std::io::Error)` | `{0}` |
| `Json(#[source] serde_json::Error)` | `{0}` |

## mbr-mcp-install

- `struct Entry { pub name: String, pub command: String, pub args: Vec<String>, pub env: BTreeMap<String, String> }` (`Serialize` as `{command, args, env}` under `mcpServers[name]`)
- `enum Target { Claude, Gemini, Copilot }` — `default_path(home: &Path) -> PathBuf`, `env_override() -> &'static str`, `resolve_path(lookup: &impl Lookup) -> Result<PathBuf>`, `FromStr` (`claude|gemini|copilot`)
- `enum Changed { Added, Updated, Unchanged, Removed }`
- `fn install(entry: &Entry, target: Target) -> Result<Changed>` / `fn install_at(entry, path: &Path) -> Result<Changed>`
- `fn uninstall(name: &str, target: Target) -> Result<Changed>` / `fn uninstall_at(name, path)`
- feature `cli`: `#[derive(clap::Parser)] enum Cli { Add { name, #[arg(long)] command, #[arg(long)] args: Vec<String>, #[arg(long)] env: Vec<String> /* K=V */, #[arg(long, default_value = "claude")] targets: Vec<Target> }, Remove { name, targets } }`

### Error (mbr_mcp_install::Error)
| Variant | Display |
|---|---|
| `Config { path: PathBuf, reason: String }` | `{path} is not a valid MCP config: {reason}` |
| `NoHome` | `cannot determine the home directory; set <TARGET>_CONFIG_PATH` |
| `Io { path: PathBuf, #[source] source: std::io::Error }` | `{path}: {source}` |
| `UnknownTarget(String)` | `unknown target `{0}` (expected claude, gemini or copilot)` |
