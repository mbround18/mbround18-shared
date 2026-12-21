# Tasks: mbr-auth-server

**Input**: `specs/033-mcp-auth-server/` (spec, plan, research R1–R19, data-model, contracts/api.md, quickstart)

**Tests**: The constitution requires test-first. Each story's tests are written first and fail before the code. Time comes from a manual `Clock` and randomness from a seeded `RandomSource` (both `mbr-testkit`); HTTP peers are `wiremock`; Postgres runs only behind `integration`. Nothing in the default suite opens a socket or calls a network.

## Phase 1: Setup

- [ ] T001 Create `crates/mbr-auth-server/` with:
  - `Cargo.toml`: `default = []`; features `axum` (axum, tower, http, serde_urlencoded), `client-metadata` (reqwest with rustls, ipnet), `mcp` (rmcp, mbr-mcp-http; implies `axum`), `graphql` (async-graphql, mbr-graphql-axum; implies `axum`), `mem`, `otel` (opentelemetry).
  - `src/lib.rs` with `#![forbid(unsafe_code)]` and the crate doc header; `README.md`; `llms.md`.
  - Root `[workspace.dependencies]`: add `mbr-auth-server` only once a member uses it (the workspace warns on an unused entry). Every dependency is already in the workspace (plan, Technical Context).
- [X] T002 [P] Add feature `server` to `crates/mbr-auth-store-postgres/Cargo.toml` (depends on `mbr-auth-server`) and to `crates/mbr-auth-testkit/Cargo.toml` (depends on `mbr-auth-server` with `mem`). Check `make deps-check` and `make deny` pass.

## Phase 2: Foundational (blocks every story)

- [X] T003 [P] Implement `AuthzError` in `crates/mbr-auth-server/src/error.rs`: `#[non_exhaustive]`, `code()` exactly as contracts/api.md (`invalid_request` … `fetch`), a `Result` alias, and the mapping to RFC 6749 error JSON. No variant holds a secret or an input value. Unit tests for every code.
- [X] T004 [P] Write failing tests in `crates/mbr-auth-server/tests/model.rs` for validation, quoting data-model.md:
  - client `name` "1–100 characters"; `redirect_uris` "1–10";
  - `state` "At most 1,024 characters"; `subject` "1–255 characters"; `extra` "at most 16 KiB serialised";
  - scope ID "1–64 characters of `[a-z0-9:._-]`"; `code_challenge` "S256 only; 43 characters, base64url";
  - metadata-document client ID "the `https` URL itself, at most 2,048 characters".
- [X] T005 Implement `Client`, `AuthorizationRequest`, `Grant`, `Code`, `TokenRecord`, `EndReason`, `Scope`, `ScopeSet`, `GrantIdentity`, `GrantSummary` in `crates/mbr-auth-server/src/model.rs` per data-model.md. Secret values are `SecretString` with redacting `Debug`; hashes are `mbr_auth_core::TokenHash`. Make T004 pass.
- [X] T006 [P] Write failing tests, then implement `ScopeCatalog` and `ScopeSet` in `crates/mbr-auth-server/src/scopes.rs` (R16):
  - `.scope(id, text).includes([...])`, with the closure computed at build;
  - `allows(&catalog, needed)` tests against the closure of the held set;
  - a loop is a `config` error naming the cycle;
  - scope text "1–200 characters"; `scopes_supported` lists the declared IDs only, sorted.
- [X] T007 [P] Write failing tests, then implement `crates/mbr-auth-server/src/redirect.rs` (R6):
  - allowed: `https` any host; `http` only to `localhost`, `127.0.0.1` or `[::1]`;
  - refused: fragments, userinfo and custom schemes;
  - matching: exact, except the port of a loopback address; scheme, host, path and query must match.
  Cases: `http://localhost:1234/cb` matches `http://localhost/cb` and `http://localhost:9/cb`; `http://example.com/cb` is refused; `https://a.test/cb?x=1` ≠ `https://a.test/cb`; `https://a.test/cb/` ≠ `https://a.test/cb`.
- [X] T008 Define the `GrantStore` port and `DynGrantStore` in `crates/mbr-auth-server/src/store.rs`, exactly as contracts/api.md: `CodeTake::{Fresh, Consumed { grant_id }, Unknown}`, `Rotation::{Rotated, Reused { grant_id }, Unknown}`, `SweepPolicy`, `SweepReport`. Native `async fn` with `Send` futures.
- [X] T009 Write `grant_store_conformance!` in `crates/mbr-auth-testkit/src/conformance/grant_store.rs` (feature `server`), following `session_store_conformance!`. It covers:
  - put/get a client; `take_request` returns once, then `None`;
  - `take_code`: `Fresh` once, then `Consumed { grant_id }`;
  - `rotate_refresh`: `Rotated`, then `Reused` for the old hash; two concurrent rotations of one hash give exactly one `Rotated` (R4);
  - `end_grant` ends access lookups; `touch_grant` updates `last_used_at`; `grants_for` lists only active grants;
  - `sweep` removes expired requests, codes and access tokens, idle grants, and clients with no grant after 24 h (R11).
- [X] T010 Implement `MemGrantStore` in `crates/mbr-auth-server/src/mem.rs` (feature `mem`), with one mutex so every take and rotate is atomic, and run `grant_store_conformance!` against it in `crates/mbr-auth-server/tests/mem_store.rs`. (Suite runs in `tests/conformance.rs`.)
- [X] T011 Implement the builder and config in `crates/mbr-auth-server/src/config.rs`: (Implemented as `AuthorizationServerBuilder` in `src/server.rs`.)
  - `AuthorizationServer::builder(issuer, resource)` with `resource`, `scope`, `default_scope`, `registration`, `consent`, `store`, `clock`, `random`, `access_ttl`, `code_ttl`, `request_ttl`, `idle_limit`, `max_lifetime`, `base_path`, then `finish()`.
  - Lifetime defaults from R11.
  - Errors with `config`: an issuer that is `http` off loopback; a resource with a fragment; no scopes; a duplicate scope; no store or consent. Resources are canonicalised (lowercase scheme and host).
  - Tests for each.
- [X] T012 [P] Implement the `Consent` port (`start`, and `error_page` defaulting to `None`), `ConsentRequest` (id, client name, client host, scopes with text, resource) and `Decision` in `crates/mbr-auth-server/src/consent.rs` (R8).
- [X] T013 [P] Implement the RFC 8414 and RFC 9728 documents in `crates/mbr-auth-server/src/metadata.rs`. Fields are exactly those listed in contracts/api.md, and `code_challenge_methods_supported: ["S256"]` is always present (R1). Snapshot tests for: dynamic registration on and off; metadata documents on and off; an issuer with a path. (Implemented as `metadata()` / `protected_resource_metadata()` in `src/server.rs`.)

**Checkpoint**: types, rules, store, config and metadata exist and pass; no flow yet.

## Phase 3: User Story 1 - Connect an AI assistant with no manual setup (P1)

**Goal**: register → authorise → consent → code → tokens → verified call. **Independent test**: `tests/flow.rs` reaches a verified `GrantIdentity` with a consent that approves at once.

- [X] T014 [US1] Write failing tests in `crates/mbr-auth-server/tests/flow.rs` driving the core with `MemGrantStore`, a manual clock and seeded randomness:
  - the full happy path, ending in `verify` returning subject, client, scopes, grant and `extra`;
  - `state` returned unchanged;
  - the code arrives at the exact redirect sent;
  - the token response has `token_type: "Bearer"`, `expires_in: 3600`, prefixes `mat_` and `mrt_`;
  - `Debug` of the response shows no token.
- [X] T015 [US1] Implement `AuthorizationServer::register` in `crates/mbr-auth-server/src/server.rs` (R7):
  - public clients only: `token_endpoint_auth_method: "none"`, grant types `authorization_code` and `refresh_token`, response type `code`;
  - `redirect_uris` required and checked by `redirect.rs`;
  - `client_name` "1–100 characters", else the host; a random 32-character ID;
  - refused with `invalid_request` when `Registration` excludes dynamic.
  - Failing cases come first in `tests/register.rs`.
- [X] T016 [US1] Implement `authorize` in `crates/mbr-auth-server/src/server.rs`:
  - checks: a known client, a matching redirect, `response_type=code`, `code_challenge_method=S256` with a 43-character challenge, scopes, resource (R9, `invalid_target`);
  - stores the `AuthorizationRequest`, which expires after 10 min;
  - returns `Consent(url)` from `Consent::start`, `RedirectError` (trusted redirect), or `ShowError` (untrusted redirect, R6).
- [X] T017 [US1] Implement `decide` in `crates/mbr-auth-server/src/server.rs`:
  - `take_request` once; expired requests are refused;
  - `Approve` narrows scopes (never widens), creates the grant and a 60 s `mac_` code, and returns the redirect with `code` and `state`;
  - `Deny` returns `error=access_denied` with `state` and stores nothing.
- [X] T018 [US1] Implement `exchange_code` in `crates/mbr-auth-server/src/server.rs` (R5):
  - `take_code`; client, redirect and resource must equal the code's; the S256 of the verifier must equal the challenge (constant-time compare);
  - on success, issue a 1 h access token and the grant's refresh token through `store.issue`.
- [X] T019 [US1] Implement `verify` and the cache in `crates/mbr-auth-server/src/server.rs` and `src/cache.rs` (R10): (The cache lives in `src/server.rs`.)
  - hash, cache lookup (2 s, at most 10,000 entries), then `store.access`;
  - checks: expiry, grant ended, idle limit, resource equals the one asked;
  - `touch_grant` at most hourly.
  - Returns `GrantIdentity`; failures are `invalid_token`. Make T014 pass.
- [X] T020 [US1] Implement the router in `crates/mbr-auth-server/src/http/` (feature `axum`, R12):
  - well-known routes (issuer path inserted per RFC 8414; `openid-configuration` alias; path-suffixed protected-resource route);
  - `/register` (JSON), `/authorize` (query; 302s), `/token` (form; `Cache-Control: no-store`), `/revoke` (form);
  - CORS `*` without credentials on metadata, register, token and revoke; RFC 6749 error JSON.
- [X] T021 [US1] Implement `bearer_layer(resource)` and `protected_resource_route(resource)` in `crates/mbr-auth-server/src/http/bearer.rs`:
  - the layer is an `mbr_mcp_http::AuthLayer`;
  - no token: 401 with `WWW-Authenticate: Bearer resource_metadata="…", scope="…"`; a bad token adds `error="invalid_token"`; a query-string token is a 400;
  - inserts `GrantIdentity` into the extensions.
  - `GrantIdentity::require(scope)` gives the 403 `insufficient_scope` answer, with `scope` and `resource_metadata`.
- [X] T022 [US1] Write `crates/mbr-auth-server/tests/mcp.rs`: an `mbr-mcp-http` mount with the bearer layer and metadata, and a `whoami` tool reading `identity_from_context::<GrantIdentity>`. A scripted client goes through the quickstart §3 sequence over `mbr-testkit-http::oneshot`: 401, both metadata reads, register, authorise, decide, token, `initialize`, `tools/call`.
- [X] T023 [US1] Implement client ID metadata documents in `crates/mbr-auth-server/src/client_metadata.rs` (feature `client-metadata`, R7):
  - the fetch: `https` with a path only, no redirects, 5 s timeout, 64 KiB cap;
  - address checks: resolve, then refuse loopback, private, link-local, CGNAT and unique-local addresses with `ipnet`, and pin the address for the connection;
  - the document's `client_id` must equal the URL; its `redirect_uris` follow R6;
  - cache by `max-age`, clamped to 5 min–24 h; on a failed refetch, reuse the last copy for up to an hour.
  - Tests in `tests/client_metadata.rs` with `wiremock`, run against a loopback server through a test-only resolver override: good document; mismatched `client_id`; oversize; redirect; private address; cache hit; stale reuse.  (The override is the hidden `allow_private_client_metadata()` builder hook; the private-address test uses the default server and asserts the mock is never hit.)

**Checkpoint**: a scripted MCP client connects end to end (MVP).

## Phase 4: User Story 2 - Stay connected, safely (P1)

**Goal**: rotation, reuse detection, narrowing, idle expiry. **Independent test**: `tests/security.rs` with a manual clock and replayed values.

- [X] T024 [US2] Write failing tests in `crates/mbr-auth-server/tests/security.rs`, one per SC-002 case:
  - PKCE: a missing challenge, `plain`, and a wrong verifier, each refused;
  - codes: reuse refused and the grant ended (its tokens then fail `verify`); an expired code (clock +61 s) refused;
  - refresh: reuse refused and the grant ended; two concurrent refreshes with one token give exactly one success;
  - scopes: a wider `scope` on refresh is `invalid_scope`; a narrower one narrows the new tokens and the grant;
  - expiry: unused for 91 days fails, while a grant used every 30 days still works after 400 days; `max_lifetime`, when set, ends a grant;
  - a token for another resource is refused.
- [X] T025 [US2] Implement `refresh` in `crates/mbr-auth-server/src/server.rs` (R4, R9):
  - `rotate_refresh`; on `Reused`, `end_grant(refresh_reuse)` and `invalid_grant`;
  - an optional narrower `scope`; a resource, if given, must equal the grant's.
- [X] T026 [US2] Make code reuse end the grant (`end_grant(code_reuse)`) in `exchange_code`, and apply idle and maximum-lifetime checks in `verify` and `refresh`. Make T024 pass.
- [ ] T027 [US2] Implement `sweep()` in `crates/mbr-auth-server/src/server.rs` (R11), and document running it on a `tokio::time::interval` in the guide.

## Phase 5: User Story 5 - Scopes that follow the code, wired automatically (P1)

**Goal**: rmcp tools, axum routes and GraphQL fields declare scopes where they are defined, are enforced on every path, step up cleanly, and mount in one call. **Independent test**: quickstart §3b, with the `Lore` test service.

- [X] T028 [US5] Write the shared test service in `crates/mbr-auth-server/tests/support/lore.rs`: (`tests/support/lore.rs`.)
  - an rmcp `Lore` server with `search` (`mcp_scopes(["lore:read"])`), `write` (`mcp_scopes(["lore:write"])`) and `version` (`mcp_public()`), plus `tool_catalog!(Lore)`;
  - a REST route `POST /api/lore` and an async-graphql `Query.lore` field, each scoped;
  - a catalogue where `lore:write` includes `lore:read`.
- [X] T029 [US5] Write failing tests in `crates/mbr-auth-server/tests/scopes.rs` (R13, R14): (Tests live in `tests/mcp.rs`.)
  - `ToolScopes::from_tools` accepts the service and fails, naming the tool, for: no key, both keys, an empty array, an undeclared scope;
  - `Scoped<Lore>` `list_tools`: a `lore:read` grant sees `search` and `version`; `lore:write` sees all three (inclusion); no identity sees only `version`;
  - `call_tool` of `write` with `lore:read` gives JSON-RPC `-32003` with `data.error = "insufficient_scope"` and `data.scopes = ["lore:write"]`, and the handler never runs (a counter in the test server stays 0).
- [X] T030 [US5] Implement `mcp_scopes`, `mcp_public`, `ToolScopes` and the `tool_catalog!` macro in `crates/mbr-auth-server/src/mcp/scopes.rs` (feature `mcp`), using `_meta` keys `io.mbround18/scopes` and `io.mbround18/public`.
- [X] T031 [US5] Implement `Scoped<S: ServerHandler>` in `crates/mbr-auth-server/src/mcp/scoped.rs`:
  - delegate every `ServerHandler` method, filtering `list_tools` and guarding `call_tool`;
  - the caller comes from `mbr_mcp_http::identity_from_context::<GrantIdentity>`.
  Make T029 pass.
- [X] T032 [US5] Write failing tests in `crates/mbr-auth-server/tests/stepup.rs` (R14, R15), over `mbr-testkit-http`: (Tests live in `tests/mcp.rs`.)
  - `tools/call write` with a `lore:read` token gets a 403 `WWW-Authenticate` with `error="insufficient_scope"`, `scope="lore:read lore:write"` and `resource_metadata`, and the server counter stays 0;
  - a batch with `search` and `write` is refused whole;
  - `tools/call search` passes, with the body reaching the server byte for byte;
  - a body over the limit gets 413;
  - step-up: `authorize` asking for `lore:read lore:write` gives a `ConsentRequest` with `already_granted = ["lore:read"]`; approval ends the old grant as `superseded` and the new token can call `write`; a denial leaves the old grant working.
- [X] T033 [US5] Implement the step-up check in `crates/mbr-auth-server/src/mcp/stepup.rs` (a tower layer in front of the MCP service, reading the JSON-RPC body and re-attaching it), and step-up consent in `authorize` and `decide` in `crates/mbr-auth-server/src/server.rs` (`already_granted`; `superseded` only after the new grant exists). Make T032 pass.
- [X] T034 [US5] Implement `McpApp` in `crates/mbr-auth-server/src/mcp/app.rs` (R17): `builder(&authz).server(path, factory).body_limit(..).finish()`. It:
  - reads `ToolCatalog::tools()` and validates;
  - adds tool scopes to `scopes_supported` and registers each path as a resource;
  - builds `mbr_mcp_http::MountTable` with `Layers { auth: bearer + step-up, metadata: protected_resource_route }` and `Scoped` servers;
  - merges `authz.router()`.
  Move `tests/mcp.rs` (T022) onto `McpApp`; the wiring in its setup must be under 25 lines (SC-007).
- [X] T035 [P] [US5] Write failing tests, then implement the axum pieces in `crates/mbr-auth-server/src/http/` (R18): (Tested in `tests/http.rs`.)
  - the `GrantIdentity` extractor (401 challenge when absent);
  - layers `bearer(resource)`, `optional_bearer(resource)` and `require_scope(scope)` (403 with the MCP-style challenge, inclusion applied);
  - all `Clone + Send + Sync`, stacking under `mbr-server`.
  Tests in `tests/routes.rs` on `POST /api/lore`.
- [X] T036 [P] [US5] Write failing tests, then implement `crates/mbr-auth-server/src/graphql.rs` (feature `graphql`, R19):
  - `GrantContext` (`mbr_graphql_axum::RequestContext`) copies `GrantIdentity` into the operation data;
  - `ScopeGuard::new(scope)` refuses with field error `extensions.code = "INSUFFICIENT_SCOPE"` and `extensions.scopes`; `ScopeGuard::declared()` lists the guards' scopes.
  Tests in `tests/graphql.rs`: a query with a guarded and an unguarded field returns data for one and the error for the other; inclusion applies; every declared guard scope is in the catalogue.
- [X] T037 [US5] Write `crates/mbr-auth-server/tests/every_path.rs` (SC-008). For each surface (MCP over HTTP, the `Scoped` server directly, the REST route, the GraphQL field) and each caller (no token, `lore:read`, `lore:write`, a token for another resource, a revoked token), assert the outcome from one table. Every refusal must be the documented one.

## Phase 6: User Story 3 - Disconnect (P2)

**Goal**: revocation by client or service within 5 s, and a list of grants. **Independent test**: `tests/revoke.rs`.

- [X] T038 [US3] Write failing tests in `crates/mbr-auth-server/tests/revoke.rs`: (Covered in `tests/security.rs` and `tests/http.rs`.)
  - `revoke_grant` makes the next `verify` fail at once in the same process, and within 2 s on a second server instance sharing the store (cache window, R10);
  - `revoke_token` with an access or refresh token ends its grant;
  - an unknown token gets the same answer as a known one;
  - `grants_for(subject)` lists client name, scopes, created and last used, without ended grants.
- [X] T039 [US3] Implement `revoke_token`, `revoke_grant` (clearing this process's cache entries for the grant) and `grants_for` in `crates/mbr-auth-server/src/server.rs`, and `/revoke` in the router. Make T038 pass.

## Phase 7: User Story 4 - Adopt it in a service (P2)

**Goal**: short wiring, a durable store, documentation. **Independent test**: the doctest compiles; the conformance suite passes on Postgres.

- [X] T040 [P] [US4] Write migration `crates/mbr-auth-store-postgres/migrations/server/0001_authz.sql`: tables `authz_clients`, `authz_requests`, `authz_grants`, `authz_codes`, `authz_tokens`, with hashes as primary keys and indexes for `grants_for` and `sweep`. Run it through its own migrator, like the `compat` set.
- [X] T041 [US4] Implement `PgGrantStore` in `crates/mbr-auth-store-postgres/src/server.rs` (feature `server`):
  - atomic takes with `UPDATE … RETURNING`;
  - `rotate_refresh` as one statement plus a rotated lookup (R4);
  - a `HealthCheck`.
  - Run `grant_store_conformance!` in `crates/mbr-auth-store-postgres/tests/server_conformance.rs` behind `integration`, with labelled test containers. (Lives in `tests/conformance.rs` as `mod grants`, beside the session and passkey suites; migrations tracked in `_sqlx_migrations_authz`.)
- [ ] T042 [P] [US4] Write the wiring doctests in `crates/mbr-auth-server/src/lib.rs` and `README.md`. Add a `ReadmeDoctests` include.
  - the short path, under 25 lines: builder with scopes, `MemGrantStore`, a consent hook, `McpApp`;
  - the manual path, under 40 lines (SC-004): `router()`, `bearer_layer`, `protected_resource_route` and an `mbr-mcp-http` mount.
- [ ] T043 [P] [US4] Add the `examples/mcp-demo.rs` example (features `axum`, `mem`, `client-metadata`):
  - `http://localhost:8787/mcp` through `McpApp`, with `whoami` (public), `search_lore` (`lore:read`) and `write_lore` (`lore:write`);
  - a GraphQL endpoint with a guarded field;
  - a plain consent page listing the scopes, with the new ones marked on step-up, which approves as `demo` and lets you untick scopes;
  - a `/grants` page that lists and revokes grants.
  It exists for quickstart §4.
- [ ] T044 [P] [US4] Document wiring the bearer layer and metadata in `crates/mbr-mcp-http/llms.md` and `README.md`. Replace "Do not implement the OAuth authorisation flow here; 006 owns it" with a pointer to `mbr-auth-server`.

## Phase 8: Polish & cross-cutting

- [X] T045 [P] Add spans (`authz.register`, `authz.authorize`, `authz.decide`, `authz.token`, `authz.revoke`, `authz.verify`, `authz.scope_check` with the attributes in contracts/api.md, and the `mbr_authz.scope_denials` counter) and the `otel` counters in `crates/mbr-auth-server/src/metrics.rs`, following `crates/mbr-auth-axum/src/metrics.rs`, with labels from fixed sets only.
- [X] T046 Write `crates/mbr-auth-server/tests/no_secrets.rs`: run the full flow and every failure path under `mbr_auth_testkit::capture_spans`. Assert that no token, code, verifier, `state` or challenge value appears in any captured span, event or error `Display` (SC-005).
- [ ] T047 [P] Write `crates/mbr-auth-server/llms.md` and `docs/guides/mcp-auth-server.md`. The guide covers:
  - consent-page duties from R8 (check the signed-in person, forbid framing) and showing the new scopes on step-up;
  - declaring scopes on tools, routes and fields, and inclusion;
  - `McpApp` versus manual wiring; sweeping; lifetimes; real clients.
  Also update the root README crate table and CHANGELOG Unreleased, then run `make llms`.
- [ ] T048 Full gate: `make fmt-check llms-check templates-check lint doc check-features deps-check deny test`; then `make clean-house`.
- [ ] T049 Quickstart §4 on the owner's machine:
  - Claude Code and the MCP Inspector connect to `mcp-demo` with no manual setup (SC-001);
  - each steps up from `lore:read` to `lore:write` after one consent (SC-009);
  - revocation from `/grants` is seen within 5 s (SC-003).
  Record what each client did.
- [ ] T050 Tell ThunderForge the crate is ready (after release), naming the `TODO(shared): mcp-oauth-authorization-server` markers it replaces (SC-006), and that 034's generated tools will plug into `McpApp` with the same scopes.

## Dependencies

- Phase 1 → Phase 2 → US1 → US2 → US5 → US3 → US4 → Polish. US3 can run alongside US5 once US2 is done.
- Within Phase 2: T005 needs T004; T008 needs T005; T009 and T010 need T008; T011 needs T008 and T012.
- T020–T022 need T014–T019; T023 needs T015.
- T030–T031 need T006 and T021; T033 needs T031 and T017; T034 needs T033; T035 and T036 need T006 and T019; T037 needs T034–T036.
- T041 needs T009 and T040; T042–T044 need T034.

## Parallel examples

- Phase 2: T003, T004, T007, T012, T013 together (separate files).
- US5: T035 (axum) and T036 (GraphQL) together, alongside T030–T034 (rmcp).
- US4: T040, T042, T043, T044 together.
- Polish: T045 and T047 together.

## Implementation strategy

1. **MVP = Phases 1–3**: a scripted client connects end to end over the in-memory store. That alone lets ThunderForge try the API.
2. **Phase 4** is required before any real deployment: it holds the security guarantees.
3. **Phase 5** is what makes it pleasant to adopt: scopes declared next to tools, routes and fields, enforced everywhere, and one-call mounting. It is what ThunderForge will touch daily.
4. **Phases 6 and 7** make it operable: revocation and Postgres.
5. **Polish**, then T049 with real clients before release.
