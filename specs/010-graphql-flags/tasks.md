# Tasks: GraphQL Axum Integration and Runtime Feature Flags

**Input**: Design documents from `/specs/010-graphql-flags/`

**Prerequisites**: plan.md, spec.md, research.md, data-model.md, contracts/ (graphql-handlers.md, request-context.md, schema-export.md, flags.md). Crates from 002 (`mbr-config`), 003 (`mbr-errors` with `graphql`, `mbr-testkit-http`), 005 (`RequestId` type, `Hardening`, `spawn`) must exist in the workspace.

**Tests**: Requested by the spec (every user story names an Independent Test); tests are written first and must fail before implementation. HTTP tests use `mbr-testkit-http` (`send_json`, `oneshot`, `spawn`, `capture_logs`).

## Format: `[ID] [P?] [Story] Description`

- **[P]**: Can run in parallel (different files, no dependencies)
- **[Story]**: US1 hardened schema + context (P1), US4 runtime flags (P1), US2 WebSocket (P2), US3 SDL contract (P2), US5 GraphiQL (P3)

## Path Conventions

Library crates under `crates/mbr-graphql-axum/` and `crates/mbr-flags/`; reference wiring in `apps/example-service/`; committed SDL at `packages/contracts/schema.graphql`; root `Makefile`, `.github/workflows/ci.yml`, `templates/ci.yml`, `CHANGELOG.md`.

## Phase 1: Setup (Shared Infrastructure)

- [x] T001 Add workspace dependencies to root `Cargo.toml` `[workspace.dependencies]`: `async-graphql = "7"`, `async-graphql-axum = "7"`, `async-graphql-parser = "7"`, `arc-swap = "1"`, `notify = "8"`, `sha2 = "0.10"`, `similar`, `toml`, `futures`, `tokio-tungstenite` (dev), `tempfile` (dev); confirm `axum = "0.8"`, `tower = "0.5"`, `clap = "4"`, `serde`, `serde_json`, `tracing`, `thiserror` already present
- [x] T002 [P] Create `crates/mbr-graphql-axum/Cargo.toml` (workspace-inherited package fields, `lints.workspace = true`, features `default = ["axum"]`, `axum`, `upload` (implies `axum`), `contract`, `flags` (implies `axum`), optional deps per research R11, `mbr-errors` with `graphql`, `mbr-config`) and `src/lib.rs` with `#![forbid(unsafe_code)]`, crate docs placeholder, module declarations gated by feature
- [x] T003 [P] Create `crates/mbr-flags/Cargo.toml` (features `default = []`, `axum`, `watch`; deps `arc-swap`, `serde`, `serde_json`, `toml`, `futures`, `tokio` (`sync`, `rt`), `tracing`, `thiserror`, `mbr-config`; optional `axum`, `tower`, `notify`) and `src/lib.rs` with `#![forbid(unsafe_code)]`
- [x] T004 [P] Add `schema-check`, `schema-bless`, `wasm-check` targets to `Makefile` per `contracts/schema-export.md`; add `wasm-check` to `check`; document them in `CONTRIBUTING.md`

## Phase 2: Foundational (Blocking Prerequisites)

- [x] T005 [P] Implement `crates/mbr-graphql-axum/src/error.rs`: `GraphqlError` (`#[non_exhaustive]`: `Config`, `Io`, `Handler`), `Result<T>`, `From<GraphqlError> for mbr_config::StartError`
- [x] T006 [P] Implement `crates/mbr-flags/src/error.rs`: `FlagsError` (`#[non_exhaustive]`: `Parse`, `Read`, `UnsupportedFormat`, `Deserialize`, `Watch`, `NoStore`), `Result<T>`, `From<FlagsError> for mbr_config::StartError`
- [x] T007 [P] Implement `crates/mbr-flags/src/flags.rs`: `Flags` trait, `impl_flags!` macro, `FlagValue` (`#[non_exhaustive]`, `From<serde_json::Value>`/`Into`), `Partial`, `field_kinds::<F>()` (names + kinds from `F::default()`), `merge(base: Value, partials: &[Partial]) -> Value` (later wins per top-level key), `changed_fields(old, new) -> Vec<String>`; unit tests in the same file for merge/changed_fields
- [x] T008 [P] Implement `crates/mbr-flags/src/source/mod.rs`: `FlagsSource` trait (`load`, `changes` default `None`, `name`), private `BoxSource` dyn wrapper
- [x] T009 Create `crates/mbr-graphql-axum/tests/support/mod.rs`: fixture schema (`Query { ping, nested: Node, expensive(n: Int!): [Item!]! #[graphql(complexity = "n * 10")], not_found, boom_anyhow, boom_panic, who_am_i (reads TestPrincipal), cached_twice (uses RequestCache), flag_on (reads FlagsSnapshot<TestFlags>) }`, `Mutation { echo(s: String!): String! }`, `Subscription { ticks(n: Int!): impl Stream<Item = i32> }`), `TestPrincipal(String)` extension, `inject_layer(request_id: Option<&str>, principal: Option<&str>)` tower layer, `TestFlags { enabled: bool }`
- [x] T010 [P] Create fixture SDLs `crates/mbr-graphql-axum/tests/fixtures/base.graphql` (hand-written, covers scalar, type implements, interface, union, enum, input, args with Int/Float/String/Boolean/enum/list/object/null defaults, `schema {}` block, an `extend type`, descriptions, `@deprecated`), `reordered.graphql` (same contract: reordered definitions/fields/args, descriptions changed, directive args changed), `renamed.graphql` (one field renamed, one arg nullability changed)

**Checkpoint**: both crates compile empty with their features; fixture schema and SDLs exist; `make lint` green.

---

## Phase 3: User Story 1 - Hardened schema with per-request context (Priority: P1) 🎯 MVP

**Goal**: `GraphqlApp::builder(schema).finish()?.router()` serves POST with env-driven limits/introspection, runs `DefaultContext` + app `RequestContext`, and classifies every error (`code`, `requestId`, `INTERNAL` rewrite).

**Independent Test**: `oneshot` suite posts to the fixture schema: 13-deep rejected `QUERY_TOO_DEEP`, 12-deep ok; `__schema` rejected by default and allowed with `GRAPHQL_INTROSPECTION=true`; resolver sees `TestPrincipal` and a fresh `RequestCache`; `NOT_FOUND` + `requestId`; `anyhow`/panic → `"internal error"` + `INTERNAL` + one `error` log.

### Tests for User Story 1

- [x] T011 [P] [US1] Write `crates/mbr-graphql-axum/tests/limits.rs`: defaults 12/1000; `GraphqlLimits::from_lookup` with `HashMap` for `GRAPHQL_MAX_DEPTH=0`, `=abc`, `=-1` → `GraphqlError::Config` naming the var; 13-deep query → `code: QUERY_TOO_DEEP`, `data: null`; 12-deep → ok; `expensive(n: 200)` → `QUERY_TOO_COMPLEX`; builder `.limits()` overrides env; pin async-graphql's two rejection messages
- [x] T012 [P] [US1] Write `crates/mbr-graphql-axum/tests/toggles.rs`: `__schema` rejected with `INTROSPECTION_DISABLED` when lookup lacks `GRAPHQL_INTROSPECTION` (test must force `.introspection(false)`-equivalent via lookup in debug builds: assert using an explicit `GRAPHQL_INTROSPECTION=false` and separately that unset + `cfg!(debug_assertions)` yields on); `GRAPHQL_INTROSPECTION=true` → `__schema` ok; `GET /graphql` → 405 `Allow: POST` by default
- [x] T013 [P] [US1] Write `crates/mbr-graphql-axum/tests/context.rs`: with `inject_layer(Some(id), Some("alice"))`, `who_am_i` returns `"alice"`; `cached_twice` proves one `RequestCache` per operation (counter == 1 within an operation, resets across operations); batch POST of two operations shares `requestId` and gets two caches; app `RequestContext` impl overriding `extend_async` is awaited; without `inject_layer`, `requestId` absent from error extensions (not `null`)
- [x] T014 [P] [US1] Write `crates/mbr-graphql-axum/tests/errors.rs`: `not_found` → `extensions.code == "NOT_FOUND"`, `status == 404`, `requestId == id`; `boom_anyhow` → message `"internal error"`, `code: INTERNAL`, `capture_logs()` holds exactly one `error` event `graphql.internal_error` with `request_id` and the original text; `boom_panic` → same shape, no HTTP 500; SC-002 fuzz-style loop: 100 random `anyhow` messages, none appears in any response body

### Implementation for User Story 1

- [x] T015 [P] [US1] Implement `crates/mbr-graphql-axum/src/limits.rs` (`GraphqlLimits`, `Default`, `from_env`, `from_lookup` via `mbr_config::Resolver::parse::<usize>`, zero/unparsable → `Config`)
- [x] T016 [P] [US1] Implement `crates/mbr-graphql-axum/src/toggles.rs` (introspection/playground resolution: builder > env > `cfg!(debug_assertions)` for introspection only; env parsing `true`/`1` case-insensitive)
- [x] T017 [P] [US1] Implement `crates/mbr-graphql-axum/src/context.rs` (`RequestContext` trait with `extend`/`extend_async`, private `DynRequestContext` + blanket impl, `DefaultContext`, `RequestCache` TypeMap with `Mutex`, `ContextChain` running default then app)
- [x] T018 [US1] Implement `crates/mbr-graphql-axum/src/classify.rs` (`finish(response, request_id: Option<&RequestId>) -> Response`: limit-message → `QUERY_TOO_DEEP`/`QUERY_TOO_COMPLEX`; introspection message → `INTROSPECTION_DISABLED`; delegate to `mbr_errors::graphql::classify` then upper-case `code`; missing code → `INTERNAL` + `"internal error"` + one `error!` event; attach `requestId`; `JoinError` → `INTERNAL`) (depends on T015 message pins)
- [x] T019 [US1] Implement `crates/mbr-graphql-axum/src/handlers/post.rs` (axum handler: `GraphQLBatchRequest` extractor; 415 for multipart without `upload`; per-operation `ContextChain::extend_async`; `tokio::task::spawn(schema.execute_batch)`; `graphql.execute` span; `classify::finish` per response; JSON response) and `handlers/mod.rs`
- [x] T020 [US1] Implement `crates/mbr-graphql-axum/src/app.rs` (`GraphqlApp`, `GraphqlAppBuilder` with `.limits`, `.introspection`, `.playground`, `.path`, `.request_context`, `.on_connection_init` (stored, used in US2), `.schema_hash` (stored, used in US3), `.finish()` applying `limit_depth`/`limit_complexity`/`disable_introspection`, building `Router<St>` with POST route and GET → 405 `Allow: POST` placeholder; `router()`, `schema()`, `sdl()`) (depends on T015–T019)
- [x] T021 [US1] Wire `crates/mbr-graphql-axum/src/lib.rs` re-exports and a doctest wiring example (builder + `DefaultContext` + mount); run T011–T014 green; `cargo doc -D warnings` clean

**Checkpoint**: US1 complete; POST GraphQL with hardening, context and error mapping independently testable.

---

## Phase 4: User Story 4 - Runtime flags without redeploy (Priority: P1)

**Goal**: `FlagStore<F>` with env/file/memory sources, `ArcSwap` snapshot, `reload`/`subscribe`, file hot-reload behind `watch`, scope overrides, axum extractor/layer, and GraphQL injection via `mbr-graphql-axum` feature `flags`.

**Independent Test**: file written → store with `FileSource` + `watch` → file edited → `subscribe().changed().await` → new snapshot (no sleep); the same struct loads identically from `EnvSource` (HashMap lookup) and `MemSource`; invalid write keeps the previous snapshot and warns; `for_scope` merges without touching the global; extractor sees the request-start snapshot.

### Tests for User Story 4

- [x] T022 [P] [US4] Write `crates/mbr-flags/tests/store.rs`: `TestFlags { new_checkout: bool, retries: i64, greeting: String, limits: Limits }` with `impl_flags!`; defaults when no source sets anything; `MemSource` set → `reload()` returns `["new_checkout"]` → `snapshot()` updated; `subscribe()` observes it; two stores in one process independent; failing source (a `FailingSource` test impl) keeps previous snapshot, `reload()` is `Err`, `capture_logs()` has one `flags.reload_failed` warn and the event carries no values; `flags.reloaded` lists changed names only
- [x] T023 [P] [US4] Write `crates/mbr-flags/tests/sources.rs`: `EnvSource::for_flags_with::<TestFlags>(HashMap)` — `FLAG_NEW_CHECKOUT=true|1|FALSE|0`, `FLAG_RETRIES=3`, `FLAG_GREETING=hi`, custom `.prefix("APP_")`, `FLAG_NEW_CHECKOUT=maybe` → `FlagsError::Parse { source_name: "env", key }`; `FileSource` TOML and JSON from `tempfile`, `.yaml` → `UnsupportedFormat`, missing file → `Read`; precedence `Mem → File → Env` with env winning per key; unknown file key ignored with `debug`; `testkit::assert_source_contract` run against all three sources
- [x] T024 [P] [US4] Write `crates/mbr-flags/tests/watch.rs` (feature `watch`): temp dir + `flags.toml`; store with `FileSource`; `let mut rx = store.subscribe()`; rewrite file → `rx.changed().await` → snapshot reflects; write invalid TOML → previous snapshot retained, one `flags.reload_failed`; delete file → retained, one warning; recreate valid → `rx.changed()` → applied; whole test bounded by `tokio::time::timeout(5s)` as the only time use
- [x] T025 [P] [US4] Write `crates/mbr-flags/tests/scope.rs`: `HouseholdOverrides` implementing `ScopeOverrides<TestFlags, HouseholdId>` returning `new_checkout=false` for `h-1`; `for_scope(&h1)` false, `for_scope(&h2)` global, `snapshot()` unchanged; `NoOverrides` default returns the global snapshot
- [x] T026 [P] [US4] Write `crates/mbr-flags/tests/axum.rs` (feature `axum`): router with `AppState { flags: Arc<FlagStore<TestFlags>> }` + `FromRef`; handler with `Flags<TestFlags>` extractor returns the value; with `FlagsLayer` a test layer *after* it reads `FlagsSnapshot` from extensions and the handler sees the same `Arc` (pointer-equal) even if `reload()` runs mid-request (reload triggered from inside the handler before extraction); extractor without store in state → 500 `NoStore`
- [x] T027 [P] [US4] Write `crates/mbr-graphql-axum/tests/flags_injection.rs` (feature `flags`): `GraphqlApp::builder(..).flags::<TestFlags>()` with `FlagStore<TestFlags>` in state and `FlagsLayer`; `flag_on` resolver returns the snapshot value; two operations in one batch see the same snapshot

### Implementation for User Story 4

- [x] T028 [P] [US4] Implement `crates/mbr-flags/src/source/mem.rs` (`MemSource`: `new`, `from(Partial)`, `set`, `clear`, `replace`, `Clone`, `FlagsSource` impl, `name = "mem"`)
- [x] T029 [P] [US4] Implement `crates/mbr-flags/src/source/env.rs` (`EnvSource::for_flags::<F>()`, `for_flags_with::<F>(lookup)`, `.prefix()`, key derivation `snake_case → SCREAMING_SNAKE`, kind-directed parsing per `contracts/flags.md`, `name = "env"`)
- [x] T030 [P] [US4] Implement `crates/mbr-flags/src/source/file.rs` (`FileSource::new`, extension dispatch TOML/JSON → `Partial`, `Read`/`UnsupportedFormat`/`Parse` errors, unknown-key `debug` log, `name = "file"`; `#[cfg(feature = "watch")] changes()` using `notify::RecommendedWatcher` on the parent dir, filtered to the path, forwarded to a `futures::channel::mpsc` → `BoxStream<()>`)
- [x] T031 [P] [US4] Implement `crates/mbr-flags/src/scope.rs` (`ScopeOverrides<F, S>` trait, `NoOverrides`)
- [x] T032 [US4] Implement `crates/mbr-flags/src/store.rs` (`FlagStore<F>`: `ArcSwap<F>`, `watch::Sender`, sources, overrides; `builder()`, `FlagStoreBuilder::{source, scope_overrides, finish}` performing first reload and failing fast; `snapshot`, `reload` (merge, deserialise, swap, `send_replace`, `flags.reloaded`/`flags.reload_failed` events, same-failure-streak suppression), `subscribe`, `for_scope`, `field_names`; `#[cfg(feature = "watch")]` spawn one task per `changes()` stream, abort on `Drop`) (depends on T007, T008, T028–T031)
- [x] T033 [US4] Implement `crates/mbr-flags/src/axum.rs` (feature `axum`: `FlagsSnapshot<F>` with `Deref`, `Flags<F>` `FromRequestParts<S>` with `Arc<FlagStore<F>>: FromRef<S>` reusing the extension, `FlagsLayer<F>` tower layer/service inserting the snapshot) (depends on T032)
- [x] T034 [US4] Implement `crates/mbr-flags/src/testkit.rs` (`assert_source_contract`) and `crates/mbr-flags/src/lib.rs` re-exports + doctest wiring example (store with `MemSource` + `EnvSource`, read a flag); run T022–T026 green
- [x] T035 [US4] Implement `crates/mbr-graphql-axum/src/flags.rs` (feature `flags`: `GraphqlAppBuilder::flags::<F>()` records a context step that reads `FlagsSnapshot<F>` from `parts.extensions`, or snapshots from `Arc<FlagStore<F>>` in state when the layer did not run, and inserts it into operation data); run T027 green
- [x] T036 [US4] Add benchmark `crates/mbr-flags/benches/snapshot.rs` (criterion or `std::hint::black_box` loop under `cargo bench`) asserting the SC-004 budget is measurable; record the number in the PR description

**Checkpoint**: US1 and US4 complete; the MVP (hardened GraphQL + runtime flags) is independently functional.

---

## Phase 5: User Story 2 - Subscriptions over WebSocket with payload auth (Priority: P2)

**Goal**: WS upgrade on `<path>` with protocol negotiation, `connection_init` → app hook, 4403 close on rejection, per-operation `RequestContext`.

**Independent Test**: `spawn()` real-port test with a `tokio-tungstenite` client speaking `graphql-transport-ws`: good payload → `connection_ack` then `next` frames for `ticks(3)`; bad payload → close code 4403 with the hook's reason.

### Tests for User Story 2

- [x] T037 [US2] Write `crates/mbr-graphql-axum/tests/ws.rs`: upgrade with `Sec-WebSocket-Protocol: graphql-transport-ws` accepted with that protocol echoed; same for `graphql-ws`; `connection_init {"token":"good"}` → `connection_ack`; `subscribe ticks(n:3)` → three `next` and a `complete`; the subscription resolver reads data returned by the hook (`WsUser("good")`) and `TestPrincipal` injected via `RequestContext` from upgrade `Parts`; `connection_init {"token":"bad"}` → close frame code 4403, reason `"bad token"`; test bounded by `tokio::time::timeout(5s)`

### Implementation for User Story 2

- [x] T038 [US2] Implement `ConnectionInitHook` trait, blanket impl for `Fn(Value) -> impl Future<Output = Result<Data, ConnectionInitError>>`, `ConnectionInitError::forbidden`, `AcceptAll` in `crates/mbr-graphql-axum/src/context.rs` (extend the module from T017)
- [x] T039 [US2] Implement `crates/mbr-graphql-axum/src/handlers/ws.rs` (`GraphQLProtocol` extraction over `ALL_WEBSOCKET_PROTOCOLS`, `WebSocketUpgrade::protocols`, capture `Parts`, `GraphQLWebSocket::new(..).on_connection_init(hook)` recording rejection reason in a shared slot, outgoing-frame mapper rewriting the post-rejection `Close` to 4403 + reason, per-operation `ContextChain` via `GraphQLWebSocket::with_data`/operation hook) and register the GET-with-upgrade branch ahead of the 405/playground branch in `app.rs`; run T037 green

**Checkpoint**: US1, US2, US4 work together on one router.

---

## Phase 6: User Story 3 - Committed SDL and TS contract stay in sync (Priority: P2)

**Goal**: `export-schema` subcommand, canonical SDL compare with readable diff, bless helper with `CI` guard, `sdl_hash` for `build.rs`, `/graphql/schema-hash` + `X-Contract-Hash`, all wired in the example service against `packages/contracts/schema.graphql`.

**Independent Test**: `assert_sdl_matches(base, reordered)` passes; `(base, renamed)` fails naming the type.field; bless with `EXAMPLE_SCHEMA_BLESS=1` rewrites the temp file and passes, refuses when `CI=true`; `example-service export-schema --out` writes and exits 0 without binding; hash changes when the SDL changes.

### Tests for User Story 3

- [x] T040 [P] [US3] Write `crates/mbr-graphql-axum/tests/contract.rs` (feature `contract`): `CanonicalSdl::parse(base).text()` equals a checked-in expected canonical text `tests/fixtures/base.canonical.txt` (write it by hand from the rules in `contracts/schema-export.md`, including all default-value renderings); `assert_sdl_matches(base, reordered)` ok; `(base, renamed)` → `Mismatch` whose `diff` contains the old and new `Type.field` lines; malformed SDL → `Parse { which: Actual }`; `bless_or_assert` in a `tempfile` dir: unset var + missing file → `Read` with hint; `VAR=1` → file written byte-identical to `actual` with trailing `\n`; `VAR=1` + `CI=true` → `BlessInCi`, file untouched (set env with a process-local `temp_env`-style guard, serial test)
- [x] T041 [P] [US3] Write `crates/mbr-graphql-axum/tests/build_hash.rs` (feature `contract`): `sdl_hash("tests/fixtures/base.graphql")` equals `sha256(base.canonical.txt)` computed in-test and equals the frozen literal in `contracts/schema-export.md` (fill the literal on first green run, then freeze); `sdl_hash(reordered)` is identical; `sdl_hash(renamed)` differs; stdout captured contains `cargo:rustc-env=CONTRACT_SDL_HASH=` and `cargo:rerun-if-changed=`
- [x] T042 [P] [US3] Write `crates/mbr-graphql-axum/tests/export.rs`: `run_export(sdl, --out tmp/nested/schema.graphql)` creates dirs, writes LF + single trailing newline, returns `Ok`; no `--out` writes to a captured writer (make `run_export_to(sdl, &mut impl Write)` the testable core)
- [x] T043 [P] [US3] Write `apps/example-service/tests/schema_contract.rs`: `bless_or_assert("../../packages/contracts/schema.graphql", &schema::sdl(), "EXAMPLE_SCHEMA_BLESS")` (fails until T049 blesses the file), plus a `oneshot` test that `GET /graphql/schema-hash` returns `env!("CONTRACT_SDL_HASH")` and `POST /graphql` carries `X-Contract-Hash`

### Implementation for User Story 3

- [x] T044 [P] [US3] Implement `crates/mbr-graphql-axum/src/contract.rs` (feature `contract`): `ContractError`, `CanonicalSdl::{parse, text, hash_hex}` per `contracts/schema-export.md` (fold extends, drop descriptions/directives, fact lines, const-value printer with sorted object keys, bytewise sort), `assert_sdl_matches` with `similar` unified diff of fact lines, `bless_or_assert` with `CI` guard and atomic write
- [x] T045 [P] [US3] Implement `crates/mbr-graphql-axum/src/build.rs` (feature `contract`): `sdl_hash(path)` → read, `CanonicalSdl::parse`, print `cargo:rustc-env`/`cargo:rerun-if-changed`, return hex
- [x] T046 [P] [US3] Implement `crates/mbr-graphql-axum/src/export.rs` (`ExportSchemaArgs` clap `Args`, `run_export`, `run_export_to`, atomic write helper shared with `contract.rs` via a private `fs` module)
- [x] T047 [US3] Implement `crates/mbr-graphql-axum/src/handlers/schema_hash.rs` (`GET <path>/schema-hash` text/plain; tower layer adding `X-Contract-Hash` to `<path>` responses) and wire `.schema_hash(&'static str)` in `app.rs`; run T040–T042 green
- [x] T048 [US3] Example service schema: `apps/example-service/src/schema/{mod.rs,query.rs,mutation.rs,subscription.rs}` (one query `greeting` reading `FlagsSnapshot<ExampleFlags>`, one mutation `setNote`, one subscription `ticks`), `apps/example-service/src/flags.rs` (`ExampleFlags { new_checkout: bool, greeting: String }`), `apps/example-service/build.rs` using `sdl_hash("../../packages/contracts/schema.graphql")` with `exit(1)` on error, `Cargo.toml` deps (`mbr-graphql-axum` features `flags`; `mbr-flags` features `axum`, `watch`; build-dep `mbr-graphql-axum` `default-features = false, features = ["contract"]`)
- [x] T049 [US3] Wire `apps/example-service/src/main.rs`: `Command::ExportSchema(ExportSchemaArgs)` branch before any bind; `FlagStore<ExampleFlags>` (`FileSource("flags.toml")` optional via `FLAGS_FILE`, then `EnvSource`); `GraphqlApp::builder(..).request_context(ExampleContext).schema_hash(env!("CONTRACT_SDL_HASH")).flags::<ExampleFlags>()`; `FlagsLayer`; one JSON handler using the `Flags<ExampleFlags>` extractor; keep `main.rs` under the 005 line budget by moving CLI to `src/cli.rs`; run `cargo run -p example-service -- export-schema --out packages/contracts/schema.graphql` to create the committed SDL; `make schema-check` green; `make schema-bless` refused under `CI=true`

**Checkpoint**: SDL round-trip and hash verified end to end; 012 can consume `packages/contracts/schema.graphql` and `CONTRACT_SDL_HASH`.

---

## Phase 7: User Story 5 - GraphiQL in dev only (Priority: P3)

**Goal**: `GET <path>` serves GraphiQL with the WS endpoint prefilled when `GRAPHQL_PLAYGROUND=true`; otherwise 405 `Allow: POST`.

**Independent Test**: `oneshot GET /graphql` → HTML containing `/graphql` as subscription endpoint when the toggle is on; 405 with `Allow: POST` when off.

### Tests for User Story 5

- [x] T050 [US5] Write `crates/mbr-graphql-axum/tests/playground.rs`: lookup `GRAPHQL_PLAYGROUND=true` → 200 `text/html` body contains `GraphiQL` and a `ws://`/`wss://` endpoint ending in `/graphql`; off → 405 `Allow: POST`; builder `.playground(true)` wins over env; `Allow` header lists `GET, POST` when on

### Implementation for User Story 5

- [x] T051 [US5] Implement `crates/mbr-graphql-axum/src/handlers/playground.rs` (`async_graphql::http::GraphiQLSource::build().endpoint(path).subscription_endpoint(ws_url_from_host_header)`), and the GET dispatch in `app.rs`: upgrade → ws (US2), playground on → HTML, else 405 with correct `Allow`; run T050 green

**Checkpoint**: All five stories independently functional.

---

## Phase 8: Polish & Cross-Cutting Concerns

- [x] T052 [P] Write `crates/mbr-graphql-axum/llms.md` (six sections per 001 contract; Features lists `axum`, `upload`, `contract`, `flags`; Environment table `GRAPHQL_MAX_DEPTH`, `GRAPHQL_MAX_COMPLEXITY`, `GRAPHQL_INTROSPECTION`, `GRAPHQL_PLAYGROUND`; Wiring example = the `main.rs` snippet; Test adapter = fixture schema + `inject_layer`) and `crates/mbr-graphql-axum/README.md`
- [x] T053 [P] Write `crates/mbr-flags/llms.md` (Features `axum`, `watch`; Environment `FLAG_<NAME>`, `FLAGS_FILE` (example-service only, noted); Test adapter `MemSource` + `assert_source_contract`) and `crates/mbr-flags/README.md`; update `apps/example-service/llms.md` wiring snippet
- [x] T054 [P] Add `wasm` job to `.github/workflows/ci.yml` and `templates/ci.yml` (`make wasm-check`; `templates-check` still passes) per `contracts/schema-export.md`; confirm `test` job exercises `schema_contract` with `CI=true` set so bless is refused
- [x] T055 [P] Write `docs/guides/graphql-and-flags.md` (adopting both crates, migrating nats-map `flags.rs`/`sdl_matches.rs`/GraphQL handler per SC-001, the canonical-form caveat on `@deprecated`, bless workflow) and add `Unreleased` entries for both crates in `CHANGELOG.md`
- [x] T056 Run `make llms` and `make llms-check`; commit regenerated `llms.txt` / `llms-full.txt`
- [x] T057 Run `make check` (fmt-check, lint with `-D warnings`, test `--all-features`, deny, llms-check, wasm-check) and `make schema-check`; verify SC-005 grep (`grep -r 'cfg(feature' crates/mbr-flags crates/mbr-graphql-axum` shows only `axum`, `upload`, `contract`, `flags`, `watch`); run quickstart.md end to end against the example service (`export-schema`, `GRAPHQL_PLAYGROUND=true`, `FLAG_NEW_CHECKOUT=true`)

---

## Dependencies & Execution Order

### Phase Dependencies

- **Setup (Phase 1)**: starts immediately; T002–T004 parallel after T001.
- **Foundational (Phase 2)**: depends on Phase 1; T005–T008 and T010 parallel; T009 depends on T002. BLOCKS all stories.
- **US1 (Phase 3)** and **US4 (Phase 4)**: both start after Phase 2 and are independent of each other except T027/T035 (GraphQL flags injection), which need T020 (US1 builder) and T032–T033 (US4 store + layer).
- **US2 (Phase 5)**: depends on US1 (T017, T020).
- **US3 (Phase 6)**: `contract`/`build`/`export` (T040–T046) depend only on Phase 2; T047 depends on T020; T048–T049 depend on US1, US4 (`FlagsLayer`, `.flags()`), and T046–T047.
- **US5 (Phase 7)**: depends on US1 (T020) and the WS dispatch from T039 for the GET branch ordering.
- **Polish (Phase 8)**: after all desired stories; T056 after T052–T053; T057 last.

### Within Each User Story

- Tests (T011–T014, T022–T027, T037, T040–T043, T050) are written and fail before their implementation tasks.
- `limits`/`toggles`/`context` before `classify` before `post` before `app` (US1); `flags.rs`/`source` trait before sources before `store` before `axum`/`testkit` (US4); `contract` before `build` and `schema_hash` before example-service wiring (US3).

### Parallel Opportunities

- Phase 2: T005, T006, T007, T008, T010 together.
- US1 tests T011–T014 together; US1 impl T015, T016, T017 together.
- US4 tests T022–T027 together; US4 impl T028–T031 together.
- US3 tests T040–T043 together; US3 impl T044–T046 together.
- Polish T052–T055 together.
- US1 and US4 can be developed by two people concurrently; US3's contract module (T040–T046) by a third.

---

## Parallel Example: User Story 4

```bash
# Tests first, all in parallel (different files):
Task: "Write crates/mbr-flags/tests/store.rs"
Task: "Write crates/mbr-flags/tests/sources.rs"
Task: "Write crates/mbr-flags/tests/watch.rs"
Task: "Write crates/mbr-flags/tests/scope.rs"
Task: "Write crates/mbr-flags/tests/axum.rs"

# Then sources and the scope trait in parallel:
Task: "Implement crates/mbr-flags/src/source/mem.rs"
Task: "Implement crates/mbr-flags/src/source/env.rs"
Task: "Implement crates/mbr-flags/src/source/file.rs"
Task: "Implement crates/mbr-flags/src/scope.rs"
# Then store.rs, then axum.rs + testkit.rs + lib.rs
```

---

## Implementation Strategy

### MVP First (US1 + US4)

1. Phase 1 Setup, Phase 2 Foundational.
2. Phase 3 (US1): hardened POST handler with context and error mapping — validate with T011–T014.
3. Phase 4 (US4): `FlagStore` with three sources, watch, scope, axum and GraphQL injection — validate with T022–T027.
4. **STOP and VALIDATE**: `make lint test`; the example service is not yet changed, so the MVP is the two crates with their tests and doctests.

### Incremental Delivery

1. MVP (US1 + US4) → commit.
2. US2 WebSocket → T037 green → commit.
3. US3 contract/export/hash + example-service schema and `packages/contracts/schema.graphql` → `make schema-check` green → commit (this is the hand-off point for 012).
4. US5 GraphiQL → commit.
5. Polish: llms fragments, `make llms`, CI wasm job, guide, CHANGELOG → `make check` → commit.

### Minimum verification while iterating

Per task: `cargo test -p <crate> --all-features --test <file>` and `cargo clippy -p <crate> --all-features --all-targets -- -D warnings`. Per story checkpoint: the crate's full test suite plus `cargo build --target wasm32-unknown-unknown` for the affected feature set. `make check` once at the end of each phase listed above and before push.

---

## Notes

- [P] tasks = different files, no dependencies
- Every task names exact paths; test files precede the modules they exercise
- Commit after each task or logical group (signed, via `gitops`)
- No cargo feature may gate a limit or toggle (SC-005); if a task is tempted to, it is wrong
- The hash literal in T041 is frozen after the first green run and shared with 012; changing the canonical form afterwards is a breaking change

## Deviations (recorded at implementation)

- **mbr-flags:** the `Flags<F>` extractor is `mbr_flags::axum::Flags`; `FlagsLayer::new(store)`; a missing layer is `NoStore` from the `FlagsSnapshot` extractor. `reload()` notifies subscribers only when a flag changed. The watch test polls rather than awaiting one event. `testkit::assert_source_contract(source, key, value, mutate)` takes a mutate closure. tokio is a direct dependency (not the workspace entry) to keep wasm builds feature-free; `testkit` is always compiled. Reload-failure log assertions live in `tests/store_failures.rs`. A `Deserialize` error's Display may include the offending value (flags are not secrets). `field_kinds()` and `field_names()` are sorted explicitly because workspace feature unification enables `serde_json/preserve_order`.
- **mbr-graphql-axum:** `.flags(store)` takes the store (not `.flags::<F>()`); `.lookup()` was added for env-free tests. Over WebSocket, app request contexts run once per connection while `DefaultContext` runs per operation; data set by the `connection_init` hook wins. Parse and validation errors map to `BAD_REQUEST`. The introspection refusal is our own "Introspection is disabled." error with `INTROSPECTION_DISABLED`. The operation type for logging comes from a keyword heuristic. Batch operations run concurrently (`join_all`). mbr-errors' `classify` is not used. Clippy forced a `Reject` enum in `post.rs`.
- **contract:** `bless_or_assert_with(path, sdl, var, &Lookup)` was added and tests use it instead of a `temp_env` guard; `build::sdl_hash_to` and `CanonicalSdl::lines()` were added; `async-graphql-value` is a workspace dependency because the parser crate does not re-export `ConstValue`/`Name`. `contracts/schema-export.md` was clarified: implicit roots for all three operation types, duplicate lines removed, graphql-js string escaping.
- **example-service:** the schema is one `src/schema.rs`, not a `schema/` directory; the CLI was not moved to `cli.rs`; there is no `ExampleContext` (only `DefaultContext`); `/api/flags` uses the `FlagsSnapshot` extractor because `api()` is `Router<()>`; the flags/GraphQL wiring is a `with_flags_and_graphql` helper in `main.rs` (clippy `too_many_lines`). The example has no WebSocket test (covered by the crate's `tests/ws.rs`).
- **T054:** GitHub Actions sets `CI=true`, so the existing `test` job already refuses bless; no extra step.
- **T036:** the benchmark is a `std::hint::black_box` loop in `benches/snapshot.rs`; it is not run in CI.
