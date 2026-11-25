---
description: "Task list for 016 declarative auth provider wiring"
---

# Tasks: Declarative Auth Provider Wiring with Roles, Groups and Passkey Approval

**Input**: `specs/016-auth-provider-macros/` (plan.md, spec.md, research.md, data-model.md, contracts/, quickstart.md)

**Tests**: The constitution (Principle IV, TDD) requires them. Each story's tests come before its implementation and must fail first.

**Commits**: One signed commit per task (or per tightly coupled pair), through `mcp__gitops__commit`. Gate each one on the targeted check named in the task. The full workspace gate runs once, in Phase 11.

## Format: `[ID] [P?] [Story] Description`

## Phase 1: Setup

- [X] T001 Add workspace deps `syn = { version = "2", features = ["full"] }`, `quote = "1"`, `proc-macro2 = "1"`, `inventory = "0.3"` and `trybuild = "1"` to the root `Cargo.toml` `[workspace.dependencies]`.
- [X] T002 [P] Scaffold the proc-macro crate `crates/mbr-auth-macros` (`proc-macro = true`, workspace lints, `forbid(unsafe_code)`, README.md, llms.md, empty `lib.rs` exporting nothing yet) and add it to the workspace members.
- [X] T003 [P] Scaffold the runtime crate `crates/mbr-auth-providers` (features `oidc` (default), `github`, `discord`, `passkeys`; deps mbr-auth-core, mbr-config, optional mbr-auth-oidc/mbr-auth-oauth; README.md, llms.md) and add it to the workspace members.

## Phase 2: Foundational (blocks every story)

- [X] T004 TDD `GroupPath` in `crates/mbr-auth-core/src/memberships.rs`. Normalization: "leading `/` added; trailing `/` removed; repeated `/` collapsed; empty segments rejected; case preserved". `is_within` is true when the path equals the parent or starts with `parent + "/"`.
- [X] T005 TDD `RoleScope`, `ScopedRole` and `Memberships` in `crates/mbr-auth-core/src/memberships.rs`: `is_empty`, `merge`, `has_role`, `in_group(path, exact)`, and capping (default 256 each, extra entries dropped in sorted order, one `warn!`). Check the serde forms against data-model.md.
- [X] T006 Add `memberships: Memberships` to `Identity` (`#[serde(default, skip_serializing_if = "Memberships::is_empty")]`, derive `Default`) in `crates/mbr-auth-core/src/identity.rs`. Fix every in-repo struct literal (`cargo check --workspace --all-features --tests`). Add a test that a 006-era serialized identity still deserializes.
- [X] T007 TDD `Requirement` (`Role{name,scope}`, `Group{path,exact}`, `Any`, `All`, non-empty), `evaluate -> Result<(), Denial{kind}>` and the audit `Display` in `crates/mbr-auth-core/src/requirement.rs`. Export from lib.rs.
- [X] T008 Add `ChallengeKind::{PasskeyApproval, ApprovalWindow}` and the provided `ChallengeStore::peek` (take plus reinsert) in `crates/mbr-auth-core/src/challenge.rs`. Override `peek` in the memory store and add it to the challenge conformance suite in mbr-auth-core's conformance module.
- [X] T009 Add the provided `UserDirectory::assigned` (default empty) and `UserDirectory::assign` (default `Unsupported`), mirror them in `DynUserDirectory`, and implement them in the memory store in `crates/mbr-auth-core/src/session/`. Add them to the conformance suite.
- [X] T010 Add `PendingLogin.provider: Option<String>` (`#[serde(default)]`) in `crates/mbr-auth-core/src/provider.rs`.
- [X] T011 [P] Add migration `crates/mbr-auth-store-postgres/migrations/0003_auth_memberships_approvals.sql`: widen the `auth_challenges.kind` CHECK and add `auth_users.assigned JSONB NOT NULL DEFAULT '{}'`. Implement `peek`, `assigned` and `assign` in the Postgres store, and run its conformance tests (testcontainers; remove the labelled containers afterwards).
- [X] T012 [P] Add the same migration for SQLite in `crates/mbr-auth-store-sqlite/migrations/0003_auth_memberships_approvals.sql` (rebuild `auth_challenges` with the wider CHECK; `assigned TEXT NOT NULL DEFAULT '{}'`). Implement `peek`, `assigned` and `assign`, and run the conformance tests.
- [X] T013 Replace `AuthState.provider` with `ProviderRegistry` (`crates/mbr-auth-axum/src/registry.rs`). `.provider(p)` registers id `p.name()`. Existing tests stay green (`cargo test -p mbr-auth-axum --all-features`).

## Phase 3: User Story 1 - Declare providers once, get working login (P1) 🎯 MVP

**Independent test**: a declaration plus `from_lookup` with a map lookup and the wiremock issuer gives per-provider login/callback and a session whose provider is the registry id.

- [X] T014 [P] [US1] Write a failing test, `crates/mbr-auth-axum/tests/multi_provider.rs`. It covers the per-id `login`/`callback` routes, 400 `invalid_state` on a cross-provider state, legacy `/auth/login` and `/auth/callback` with one provider, 400 `provider_required` on bare `/login` with two, `GET /auth/providers` listing, and session provider equal to the id.
- [X] T015 [US1] Implement the per-provider routes, the state binding check and the session provider id in `crates/mbr-auth-axum/src/routes/{login,callback}.rs`, and mount them in the router.
- [X] T016 [US1] Implement `GET <prefix>/providers` in `crates/mbr-auth-axum/src/routes/providers.rs`, listing passkeys when enabled.
- [X] T017 [P] [US1] TDD `ProviderSpec`, `ProviderKind`, `Declaration`, `LoadedProviders` and spec validation (id `^[a-z][a-z0-9-]{0,31}$`, unique) in `crates/mbr-auth-providers/src/spec.rs`.
- [X] T018 [US1] TDD the loader `load::<D>(lookup, origin)` in `crates/mbr-auth-providers/src/load.rs`. Prefix derivation, `<P>_ENABLED`, the default redirect rule (contracts/provider-env.md), the `_ISSUER_URL` alias overlay, and delegation to `from_env_prefixed` and discovery.
- [X] T019 [US1] Add `AuthStateBuilder::providers(LoadedProviders)` in `crates/mbr-auth-axum/src/state.rs`, which enables passkeys when the declaration has them, behind a `providers` feature that pulls in mbr-auth-providers.
- [X] T020 [US1] Implement `#[auth_providers]` parsing and expansion in `crates/mbr-auth-macros/src/{parse,declare}.rs`: the generated `Declaration` impl plus `specs`, `from_env` and `from_lookup`. Re-export it from `mbr_auth_providers` and add the `__require_feature_*` shims.
- [X] T021 [US1] Add an end-to-end test in `crates/mbr-auth-providers/tests/declare_e2e.rs`: `#[auth_providers(oidc(name = "keycloak"), github)]`, a map lookup, a wiremock issuer, then the axum router login redirect for each id.

## Phase 4: User Story 2 - Keycloak roles and groups on the identity (P1)

**Independent test**: a recorded Keycloak token gives realm roles, client roles scoped to the client, and normalized groups, while the coarse role is unchanged.

- [X] T022 [P] [US2] Write failing tests in `crates/mbr-auth-core/src/claims.rs` (tests module) with a Keycloak claims fixture in `crates/mbr-auth-testkit`. They cover the realm, client and group mapping, `client_filter`, caps, invalid groups being skipped, and unchanged coarse roles (SC-005).
- [X] T023 [US2] Implement `MembershipMapping` (`keycloak()`, `generic()`, `none()`) and `ClaimsConfig.memberships` (`#[serde(default)]`), and fill memberships in `map_identity`, in `crates/mbr-auth-core/src/claims.rs`. Fix the struct literals.
- [X] T024 [US2] Wire `<P>_MEMBERSHIP_CLIENTS` and the preset memberships in `crates/mbr-auth-oidc/src/config.rs`.
- [X] T025 [US2] Add `AuthedUser` (effective memberships = session snapshot merged with `assigned`, then bearer claims via `bearer_memberships`, then API key with empty memberships) in `crates/mbr-auth-axum/src/guard.rs`, plus the `AuthStateBuilder::bearer_memberships` option.
- [X] T026 [US2] Add the integration test `crates/mbr-auth-axum/tests/memberships_keycloak.rs`: a wiremock Keycloak login, after which the session and `AuthedUser` carry the expected memberships. A bearer token maps the same way.

## Phase 5: User Story 3 - Require a role or group on a route (P1)

**Independent test**: `#[require_role("admin")]` gives 200, 403 `insufficient_role` or 401 with `loginUrl`. The handler never runs on denial.

- [X] T027 [P] [US3] Write a failing test, `crates/mbr-auth-axum/tests/guards.rs`. It covers role, group (inherit and exact), any, all and stacked attributes, `RequireLayer`, response bodies that leak no names, a handler that does not run on denial, and 403 for API keys.
- [X] T028 [US3] Implement `RequirementMarker`, `Guard<R>` (`FromRequestParts`), `RequireLayer` (`named`) and the denial responses in `crates/mbr-auth-axum/src/guard.rs`.
- [X] T029 [US3] Implement the `#[require_role]`, `#[require_group]`, `#[require_any]` and `#[require_all]` expansions in `crates/mbr-auth-macros/src/guard.rs`. Re-export them from `mbr_auth_axum` (feature `macros`).
- [X] T030 [US3] Implement the startup audit in `crates/mbr-auth-axum/src/audit.rs`: `inventory` `AuditEntry` plus layer registrations, logged once from `router()`. Add a test that captures the tracing output.

## Phase 6: User Story 4 - Misconfiguration fails early (P2)

**Independent test**: the trybuild suite passes, and missing env vars produce a single aggregated error without values.

- [X] T031 [P] [US4] Add trybuild compile-fail cases for every row of contracts/declaration-macro.md and for guard misuse (empty names, invalid group, empty `any`) in `crates/mbr-auth-macros/tests/ui/` and `crates/mbr-auth-macros/tests/trybuild.rs`.
- [X] T032 [US4] Aggregate every missing required var across providers (`ConfigProblem{var, reason}`), plus `NoneEnabled` and discovery errors, in `crates/mbr-auth-providers/src/{env,error}.rs`. Test that the Display output never contains values.

## Phase 7: User Story 5 - Google sign-in (P2)

**Independent test**: the Google preset against a wiremock issuer accepts a verified email and an allowed `hd`, and rejects others with `not_a_member`.

- [X] T033 [P] [US5] Write failing tests in `crates/mbr-auth-oidc/tests/google.rs`: unverified email dropped, `hd` allow-list, `<P>_ALLOWED_DOMAINS` parsing.
- [X] T034 [US5] Implement `allowed_hosted_domains`, `require_verified_email`, the `google` preset and its env in `crates/mbr-auth-oidc/src/{config,provider}.rs`, plus the `google` kind wiring in mbr-auth-providers' loader.

## Phase 8: User Story 7 - Passkey sign-in from the declaration (P2)

**Independent test**: a `passkeys`-only declaration starts and its login uses the passkey routes. A passkey sign-in after a Keycloak sign-in carries the snapshot memberships.

- [X] T035 [P] [US7] Write a failing test in `crates/mbr-auth-axum/tests/passkey_snapshot.rs`: a provider login stores memberships, a passkey login gets the same memberships, and assigned memberships merge in.
- [X] T036 [US7] Make passkey `login_finish` return the stored identity (snapshot) and merge `assigned` at session issue, in `crates/mbr-auth-axum/src/routes/passkeys.rs` and `crates/mbr-auth-passkeys/src/ceremonies.rs`.

## Phase 9: User Story 8 - Passkey approval for a sensitive action (P2)

**Independent test**: quickstart scenarios 5 and 6 pass.

- [X] T037 [US8] Spike: hand-write the `Handler` impl that the approval macro will generate, for a `(State, Json<T>)` handler, in `crates/mbr-auth-axum/tests/approval_handler_spike.rs`, to confirm it compiles against axum 0.8. If it does not, fall back to the `ApprovalLayer`-only design (R13) and record that in research.md.
- [X] T038 [US8] Refactor the shared assertion verification out of `login_finish`, and add `approval_start(user, binding, ttl)` and `approval_finish(challenge_id, credential, expected_user)`, in `crates/mbr-auth-passkeys/src/ceremonies.rs`. Unit tests use `SoftAuthenticator`.
- [X] T039 [P] [US8] Write a failing test in `crates/mbr-auth-axum/tests/approval_flow.rs`. It covers:
  - 403 `approval_required`, then 200 on retry;
  - replay gives `approval_invalid`;
  - a changed body is rejected;
  - 413 above the limit;
  - `passkey_required`;
  - bearer callers get `approval_not_available`;
  - window mode, including expiry via `FakeClock`;
  - 10 concurrent replays give exactly 1 success;
  - the guard runs before approval.
- [X] T040 [US8] Implement the action digest, `ApprovalSpec` validation (TTL ≤ 10 min, window ≤ 15 min), `approval::check` and `ApprovalLayer` in `crates/mbr-auth-axum/src/approval/{mod,digest,layer}.rs`. Add audit events.
- [X] T041 [US8] Implement the `#[require_approval]` expansion (absorbing sibling guards, the Handler wrapper, a compile error for generic handlers and `self`) in `crates/mbr-auth-macros/src/approval.rs`, add trybuild cases, and switch part of `approval_flow.rs` to the macro.
- [X] T042 [P] [US8] Add `withApproval` to `packages/auth-client/src/approval.ts`, export it from the index, and add Vitest coverage in `packages/auth-client/src/approval.test.ts`.

## Phase 10: User Story 6 - GitHub and Discord memberships (P3)

**Independent test**: with mapping on, wiremock org/team/guild responses become groups and scoped roles. With mapping off, there are no extra calls or scopes.

- [ ] T043 [P] [US6] Implement GitHub `map_memberships` and `membership_orgs` (scope `read:org`, `/user/orgs` and `/user/teams`, which become `/<org>` and `/<org>/<team>`) in `crates/mbr-auth-oauth/src/github.rs`, with wiremock tests.
- [ ] T044 [P] [US6] Implement Discord `map_guilds` (scope `guilds.members.read`, `/users/@me/guilds/{id}/member`, which gives group `/<guild_id>` and roles scoped `Resource(guild_id)`) in `crates/mbr-auth-oauth/src/discord.rs`, with wiremock tests.

## Phase 11: Polish & cross-cutting

- [ ] T045 [P] Add `otel` feature counters (`mbr_auth.logins`, `mbr_auth.guard.denials`, `mbr_auth.approvals`) in `crates/mbr-auth-axum/src/metrics.rs`, labelled only with provider id, outcome, rule kind or mode.
- [ ] T046 [P] Write the docs:
  - `docs/guides/auth-providers.md`: declaration, env, guards, approval, and the audit deviation;
  - a migration note in `docs/guides/auth-migration.md`;
  - CHANGELOG entries;
  - README.md and llms.md updates for mbr-auth-core, -axum, -oidc, -oauth, -passkeys, -providers and -macros;
  - the lib.rs doctest wiring example.
- [ ] T047 Wire the declaration, a guarded route and an approval route into `apps/example-service`. Add the Playwright approval spec in `apps/example-web` (SC-010); run it if the environment allows, otherwise report it as deferred.
- [ ] T048 Batch-end gate: `cargo fmt --all --check`, `cargo clippy --workspace --all-features --all-targets -- -D warnings`, `cargo test --workspace --all-features`, and `pnpm --filter @mbround18/auth-client test`.

## Dependencies

- Setup (T001–T003) → Foundational (T004–T013) → user stories.
- US1 (T014–T021) depends on T013. US2 depends on T004–T006. US3 depends on T007 and US2's `AuthedUser` (T025).
- US4 depends on T020 (macro) and T018 (loader). US5 depends on US1's loader. US7 depends on T009 and US2. US8 depends on T008, US3 and T038. US6 depends on T005 only.
- Polish comes last.

## Parallel examples

- After T003: T004, T005 and T007 are separate concerns in separate files of mbr-auth-core (do them in sequence if they share lib.rs exports). T011 and T012 run in parallel.
- US1: T014 and T017 in parallel.
- US8: T039 and T042 in parallel with T038.
- US6: T043 and T044 in parallel.

## Implementation strategy

MVP = Phases 1–5 (US1–US3): a declaration with Keycloak roles and groups and route guards. Then US4 and US5 (P2 hardening and Google), US7 and US8 (passkeys and approval), and US6 (P3). Commit after each task and run the full gate once, at T048.
