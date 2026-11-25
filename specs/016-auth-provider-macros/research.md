# Research: 016 Declarative Auth Provider Wiring

Every unknown from the plan's Technical Context is resolved here. Format: Decision, Rationale, Alternatives considered.

## R1. Where the declaration's runtime lives

- **Decision**: The proc-macro emits two things for `#[auth_providers(..)]`:
  - `impl ::mbr_auth_providers::Declaration for Auth { const SPECS: &'static [ProviderSpec] = &[..]; }`
  - inherent `Auth::specs()` and `Auth::from_env(&Url) -> impl Future<Output = Result<LoadedProviders, ProviderLoadError>>` methods, which delegate to `mbr_auth_providers::load::<Auth>(&ProcessEnv, origin)`.

  `mbr-auth-axum` adds `AuthStateBuilder::providers(LoadedProviders)` and `AuthState::router()`.
- **Rationale**: The registry and loader stay framework-agnostic (FR-002, FR-028). `.router()` on `AuthState` keeps the one-call wiring (FR-007). An Actix adapter would only need its own `providers()`.
- **Alternatives**: Generating `.router()` on `Auth` itself would make generated code reference axum. Putting the loader in `mbr-auth-axum` would make the registry framework-bound.

## R2. Identity and claims shape

- **Decision**: Add `memberships: Memberships` to `Identity` with `#[serde(default, skip_serializing_if = "Memberships::is_empty")]`, and add `Default` derives. Add `memberships: MembershipMapping` to `ClaimsConfig` with `#[serde(default)]`. `map_identity` fills memberships after the coarse roles, which stay unchanged (FR-015).
- **Rationale**: Stored 006 sessions deserialize unchanged (FR-012). The coarse role logic is untouched, which SC-005 tests with recorded claims.
- **Alternatives**: A side table for memberships needs a join on every session resolve. Putting memberships only on `Session` would drop them from the passkey snapshot path.

## R3. Group normalization and inheritance

- **Decision**: `GroupPath` holds a normalized string:
  - leading `/` added;
  - trailing `/` removed;
  - repeated `/` collapsed;
  - empty segments rejected;
  - case preserved.

  `GroupPath::is_within(&parent)` is true when the path equals the parent or starts with `parent + "/"`. A group requirement defaults to `inherit = true`, and `exact` opts out.
- **Rationale**: Matches FR-014. Keycloak emits `/ops/oncall`, and some mappers emit `ops`.
- **Alternatives**: Case-folding was rejected because Keycloak group names are case-sensitive.

## R4. Guard macro expansion

- **Decision**: `#[require_role(..)]`, `#[require_group(..)]`, `#[require_any(..)]` and `#[require_all(..)]` each do three things:
  - Generate a hidden zero-sized marker type implementing `mbr_auth_axum::Requirement` (`fn requirement() -> &'static Requirement`, built once in a `LazyLock`).
  - Prepend the parameter `_: ::mbr_auth_axum::Guard<Marker>` to the handler.
  - Register an audit entry.

  Several attributes on one handler AND together. `Guard<R>: FromRequestParts<S>` resolves the principal (session, then bearer claims, then API key) and evaluates the requirement. A parts extractor runs before the body extractor, so the handler never runs on denial. `RequireLayer::new(Requirement)` is the Tower form, for `route_layer` on a group.
- **Rationale**: Uses only stable Rust (no const-generic strings). Handler bodies are untouched (SC-008).
- **Alternatives**: `RequireRole<"admin">` needs `adt_const_params`, which is unstable. A wrapper per guard is unnecessary, because parts extractors already short-circuit.

## R5. Startup audit (FR-021)

- **Decision**: Each guard or approval macro emits `inventory::submit!(AuditEntry { handler: concat!(module_path!(), "::", "<fn>"), requirement: <fn ptr>, approval: Option<..> })`. `AuthState::router()` logs every entry at info once per process, together with requirements registered through `RequireLayer::named(..)` or `ApprovalLayer::named(..)`, which carry an explicit route label.
- **Rationale**: Attribute macros cannot see the route pattern, which is bound at `Router::route` time. Naming the handler path still lets operators audit requirements against the identity provider. **Deviation:** the log names `handler` instead of a route pattern for macro-declared rules; this is recorded in the guide.
- **Alternatives**: `linkme` needs linker-section support similar to inventory's but is less portable on macOS and Windows. A `Router` extension trait (`route_guarded`) would change route registration.

## R6. Approval protocol

- **Decision**: Approval is a one-round-trip retry.
  1. The guarded request arrives without `x-auth-approval`. The server runs the role and group guards first. If the requirement is unmet, it digests the action, issues a `PasskeyApproval` challenge (`allowCredentials` set to the user's credentials, UV required, TTL default 2 min, max 10) bound to `{user, session hash, action digest, mode}`, and answers 403 `approval_required` with `approval: {challengeId, publicKey, mode, expiresAt}`.
  2. The client runs `navigator.credentials.get` and resends the same request with `x-auth-approval: base64url(JSON{challengeId, credential})`.
  3. The server atomically `take`s the challenge, checks that user, session and recomputed digest match, and verifies the assertion through the shared passkey verifier (UV, origin, RP ID, sign-count regression). On success the handler runs.
  4. In window mode, the server also inserts an `ApprovalWindow` record keyed by `sha256(session token hash)`, with `expires_at = now + window`. Later window-mode requests pass through `ChallengeStore::peek`.
- **Rationale**: Single use comes from the atomic take that already exists. Concurrent replays race on one row, so exactly one wins (SC-009). There is no separate grant endpoint or token to leak. Body binding is exact because both requests carry the same body.
- **Alternatives**: A dedicated `POST /auth/approvals` endpoint that returns a grant token needs one more round trip and a token type. Signing the digest into the WebAuthn challenge adds nothing, because the server already holds the binding.

## R7. Storage changes

- **Decision**: Migration `0003_auth_memberships_approvals` makes three changes.
  - **Postgres**: `ALTER TABLE auth_challenges DROP CONSTRAINT <name>, ADD CONSTRAINT .. CHECK (kind IN (.., 'passkey_approval','approval_window'))`, plus `ALTER TABLE auth_users ADD COLUMN assigned JSONB NOT NULL DEFAULT '{}'`.
  - **SQLite**: create `auth_challenges_new` with the wider CHECK, copy the rows, drop the old table and rename. Challenge rows are short-lived, so the rebuild is safe. Then `ALTER TABLE auth_users ADD COLUMN assigned TEXT NOT NULL DEFAULT '{}'`.
  - **Trait**: `ChallengeStore::peek` is a provided method (take plus re-insert) that both SQL stores and the memory store override with a plain `SELECT`. `UserDirectory::assigned` and `UserDirectory::assign` are provided methods (empty, or `StoreError::Unsupported`), overridden by all three stores.
- **Rationale**: Additive, as FR-030 requires. Third-party store implementations keep compiling.
- **Alternatives**: Storing approvals in a new table means three more store methods and more conformance code for little gain. In-process memory for window grants breaks with multiple replicas.

## R8. Multi-provider routing and provider binding

- **Decision**: `AuthState` holds a `ProviderRegistry` (an ordered `Vec<RegisteredProvider{ id, display_name, kind, provider }>`).
  - With one provider: `<prefix>/login` and `<prefix>/callback` (006 paths), plus `<prefix>/<id>/login` and `<prefix>/<id>/callback`.
  - With more than one: only the per-id paths. The bare `/login` answers 400 `provider_required`, with the listing URL in the message.
  - `PendingLogin` gains `provider: Option<String>` (serde default), and the callback rejects a mismatch with `invalid_state` (FR-010).
  - The session's `provider` is the registry id (FR-011).
  - The default redirect URL for provider `<id>` is `<origin><prefix>/<id>/callback` when more than one provider is enabled, else `<origin><prefix>/callback`. An explicit `<ID>_REDIRECT_URL` wins.
  - `.provider(p)` keeps working and registers id `p.name()`.
- **Rationale**: Existing redirect URIs keep working for single-provider services (SC-007).
- **Alternatives**: Encoding the provider in `state` alone, without per-id paths, leaves the callback URL ambiguous for providers that require exact redirect matches.

## R9. Environment naming and error aggregation

- **Decision**: The prefix is the provider id uppercased, with `-` replaced by `_`. The loader first checks the `<P>_ENABLED` bool (default true). Then, for every enabled provider, it checks that the per-kind required variables are present (a value or its `_FILE`), collecting all misses. Only if none are missing does it call the adapter's `from_env_prefixed` and, for OIDC, discovery. Those errors are collected too. All of them return as one `ProviderLoadError::Config(Vec<ConfigProblem>)`, whose Display lists `VAR: reason` lines and never values. `<P>_ISSUER_URL` is accepted as an alias of `<P>_ISSUER`. The loader also fails when no declared provider is enabled (FR-006).
- **Rationale**: FR-003, FR-004 and FR-006. Reuses the adapter parsing.
- **Alternatives**: A second parser per kind would duplicate the adapters.

## R10. Metrics

- **Decision**: An `otel` feature on `mbr-auth-axum` adds `opentelemetry` (`metrics`). Three counters on `global::meter("mbr-auth")`:
  - `mbr_auth.logins{provider,outcome}`
  - `mbr_auth.guard.denials{rule}` (`role|group|any|all`)
  - `mbr_auth.approvals{outcome,mode}`

  Without the feature these are no-ops. Spans are always emitted.
- **Rationale**: FR-026 with minimal default features (Principle III). The labels carry no PII.
- **Alternatives**: `tracing` metric conventions would need a metrics layer that `mbr-telemetry` does not install.

## R11. Google

- **Decision**: `OidcConfig` gains `allowed_hosted_domains: Vec<String>` and `require_verified_email: bool`. The `google` preset sets the issuer to `https://accounts.google.com`, the scopes to `openid email profile`, and `require_verified_email = true`. After ID-token verification, `email` is dropped unless `email_verified == true`. When the allow-list is non-empty, `hd` must match one entry or login fails with `not_a_member`. Env: `<P>_ALLOWED_DOMAINS`.
- **Rationale**: FR-022, reusing the OIDC stack (spec assumption). The `hd` claim is only trusted from a verified ID token.

## R12. GitHub and Discord memberships

- **Decision**:
  - **GitHub**: `map_memberships: bool` (env `<P>_MAP_ORGS`), with an optional `membership_orgs` filter (`<P>_MEMBERSHIP_ORGS`). When on, it adds the `read:org` scope and calls `GET /user/orgs` and `GET /user/teams?per_page=100`. Groups become `/<org>` and `/<org>/<team-slug>`.
  - **Discord**: `map_guilds: Vec<String>` (`<P>_MAP_GUILDS`). When non-empty, it adds the `guilds` and `guilds.members.read` scopes. For each listed guild it calls `GET /users/@me/guilds/{id}/member`: a 404 means not a member, while a 200 adds group `/<guild_id>` and roles `ScopedRole{ scope: Resource(guild_id), name: role_id }`.
  - With mapping off: no extra scope and no extra call (FR-025).
- **Rationale**: FR-023 and FR-024. Discord role ids are stable, whereas names can change.

## R13. `#[require_approval]` expansion

- **Decision**: The macro first applies any sibling `#[require_*]` attributes still on the item, so the guard parameters exist before it reads the signature. It then:
  - renames the function to `__mbr_approval_<name>`, keeping its visibility;
  - emits `#[derive(Clone, Copy)] #[allow(non_camel_case_types)] <vis> struct <name>;`;
  - emits `impl<__M, __S> Handler<(__M, T1, .., Tn), __S> for <name>`, where every non-last argument type is bound `FromRequestParts<__S> + Send`, the last is bound `FromRequest<__S, __M> + Send`, and `AuthState: FromRef<__S>` and `__S: Clone + Send + Sync + 'static`.

  `call` does four things:
  1. Evaluates the requirements of any `Guard<..>` parameters first (FR-033 ordering).
  2. Buffers the body up to the cap, or returns 413.
  3. Runs `approval::check`.
  4. Rebuilds the request and delegates to `Handler::call(__mbr_approval_<name>, req, state)`.

  A zero-argument handler uses `Handler<((),), __S>`. Generic handlers, and `self` receivers, are a compile error.
- **Rationale**: Keeps `post(name)` and the handler body unchanged (SC-008). The argument types are known to the macro, and axum's blanket impl discharges the inner bound.
- **Risk**: This depends on axum 0.8's `Handler<(M, T1..Tn), S>` shape. The first approval task is a spike that compiles this expansion by hand against axum 0.8.9 before the macro is written. Fallback: `ApprovalLayer` via `route_layer`, with the macro limited to emitting a compile error that points to it.
- **Spike result (T037)**: The hand-written expansion compiles and routes with `post(name)` on axum 0.8.9, for a `(State, Json<T>)` handler and for a zero-argument one (`crates/mbr-auth-axum/tests/approval_handler_spike.rs`). The handler design stands; no fallback is needed.

## R14. TypeScript helper

- **Decision**: `withApproval(request: () => Promise<Response>, opts?) => Promise<Response | {cancelled: true}>` in `packages/auth-client/src/approval.ts`. On a 403 body with `code === "approval_required"`, it calls `startAuthentication({ optionsJSON: approval.publicKey })` from `@simplewebauthn/browser`, which is already a dependency. It then re-invokes `request` with the `x-auth-approval` header set, through a header-injection callback. `NotAllowedError` or `AbortError` become `{cancelled: true}`.
- **Rationale**: FR-041. Cancellation is a non-error outcome.
