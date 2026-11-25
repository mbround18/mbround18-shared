# Implementation Plan: Declarative Auth Provider Wiring with Roles, Groups and Passkey Approval

**Branch**: `main` (spec dir `016-auth-provider-macros`) | **Date**: 2026-11-24 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `/specs/016-auth-provider-macros/spec.md`

## Summary

Add a declaration macro and route-guard macros on top of the 006-auth family.

- **Declaration.** `#[auth_providers(oidc(name = "keycloak", preset = keycloak), github, google, passkeys)] pub struct Auth;` generates a framework-agnostic registry (`Auth::SPECS`) and an async `Auth::from_env(&origin)` loader.
  - The loader collects every missing setting across all providers into one error.
  - It returns `LoadedProviders`.
  - `mbr-auth-axum` consumes `LoadedProviders` through `AuthStateBuilder::providers(..)` and mounts every enabled provider with `auth.router()`.
- **Roles and groups.** `Identity` gains `memberships` (scoped roles plus normalized group paths).
  - `ClaimsConfig` gains a membership mapping. Its Keycloak preset reads `realm_access.roles`, `resource_access[<client>].roles` and `groups`.
  - The same mapping runs for bearer tokens.
  - Google becomes an OIDC preset (verified email, `hd` allow-list).
  - GitHub org/team and Discord guild/role mapping are opt-in.
- **Guards.** `#[require_role]`, `#[require_group]`, `#[require_any]` and `#[require_all]` add a zero-sized `Guard<Marker>` extractor to the handler. `RequireLayer` is the Tower form.
- **Passkey approval.** `#[require_approval]` turns the handler into a unit struct that implements `axum::handler::Handler`.
  - The struct buffers the body (1 MiB cap), digests the action, checks the approval and then calls the original function. The handler and its route registration stay unchanged.
  - Approval challenges live in the existing `ChallengeStore` under two new kinds.
  - The assertion comes back in an `x-auth-approval` header on the retried request, and the challenge is consumed atomically.
  - `ApprovalLayer` is the Tower form.
  - The `@mbround18/auth-client` helper `withApproval` handles the browser side.

## Technical Context

**Language/Version**: Rust, edition 2024, MSRV 1.99.1 (workspace). `#![forbid(unsafe_code)]`, workspace lints. TypeScript 5 for `packages/auth-client`.

**Primary Dependencies**:

- Existing workspace crates: `axum 0.8`, `tower 0.5`, `http 1`, `serde`, `serde_json`, `sha2 0.10`, `secrecy`, `tracing`, `url`, `webauthn-rs-core 0.6`, `base64`, `mbr-config` (`Lookup`), `mbr-errors`.
- New, proc-macro crate only: `syn 2` (`full`), `quote 1`, `proc-macro2 1`. All three are already in the lock file.
- New runtime: `inventory 0.3`, for the startup audit of macro-declared requirements (research R5).
- New dev: `trybuild 1`, for the compile-fail tests (FR-005, SC-003).
- Optional: `opentelemetry 0.33` (`metrics`) behind a new `otel` feature on `mbr-auth-axum` (R10).

**Storage**: the existing `auth_users`, `auth_challenges` and `auth_sessions` tables in Postgres and SQLite. Migration `0003` is additive (R7):

- It adds the challenge kinds `passkey_approval` and `approval_window`. Postgres replaces the CHECK constraint; SQLite rebuilds the table, since challenge rows are ephemeral.
- It adds `auth_users.assigned JSONB/TEXT NOT NULL DEFAULT '{}'` for service-assigned memberships.
- The membership snapshot needs no column. It rides inside the existing `identity` JSON.

**Testing**: `cargo test` per crate.

- `trybuild` compile-fail tests in `mbr-auth-macros`.
- The wiremock issuer (Keycloak claims fixture), GitHub and Discord mocks from `mbr-auth-testkit`.
- `SoftAuthenticator` drives the approval ceremonies.
- `FakeClock` handles TTL and window expiry.
- A concurrency test fires N parallel replays of one approval.
- Vitest covers `withApproval`.
- Playwright SC-010 runs against `apps/example-web` (deferred to the batch-end gate; see quickstart).

**Target Platform**: Linux servers on tokio and axum. The macro output compiles on any target the runtime crates support.

**Project Type**: Cargo workspace library crates (`crates/*`) plus a TS package (`packages/auth-client`).

**Performance Goals**:

- A guard check is an in-memory set lookup: O(requirements × log memberships), no I/O.
- Approval costs one challenge-store write to issue and one atomic take to consume.
- Window mode adds one non-destructive read.

**Constraints**:

- No HTTP types in `mbr-auth-core`, `mbr-auth-providers` or the generated registry.
- Secrets stay `SecretString`.
- No roles, groups, subjects or emails in 403 bodies or metric labels.
- Body buffering is capped (413 above the cap).
- Approval and window TTLs are capped at 10 minutes and 15 minutes.
- Every opt-out is logged at startup.

**Scale/Scope**:

- 2 new crates: `mbr-auth-macros` (proc-macro) and `mbr-auth-providers` (runtime registry and loader).
- About 9 changed crates.
- 1 migration per store.
- 1 new route (`GET <prefix>/providers`) plus `<prefix>/<id>/login|callback`.
- 1 TS helper and 1 guide.

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

| Principle | Status | Notes |
|---|---|---|
| I. Agnostic core + adapters | PASS | `Memberships`, `MembershipMapping` and `Requirement` live in `mbr-auth-core` with no HTTP. The registry and loader (`mbr-auth-providers`) depend on core plus the OIDC/OAuth adapters, never on axum. The guards, `ApprovalLayer`, routes and `Handler` wrapper live in `mbr-auth-axum`, the HTTP adapter. An Actix adapter would consume `LoadedProviders` with no declaration change (FR-028). |
| II. Adoptable in one line | PASS | The quickstart wiring is under 30 lines (SC-001). Each new crate ships `README.md`, `llms.md` and a lib.rs doctest. `docs/guides/auth-providers.md` is added. Breaking `Identity`/`ClaimsConfig` literal changes get a CHANGELOG entry and a migration note in `docs/guides/auth-migration.md`. |
| III. Modern Rust, strictly linted | PASS | Edition 2024, forbid unsafe, `#[non_exhaustive]` errors (`ProviderLoadError`, `ApprovalError`). Optional integrations sit behind features (`passkeys`, `otel`, `macros`). Runtime toggles (`<ID>_ENABLED`, approval modes) are configuration, not cargo features. |
| IV. Test-first, deterministic | PASS | Requirement evaluation, group normalization and mapping are TDD'd in core. Compile-fail suite via trybuild. Clocks and RNG are injected. wiremock for every provider. No network. |
| V. Observability | PASS | Spans `auth.login`, `auth.callback`, `auth.guard`, `auth.approval.*` and `auth.memberships.fetch`. Audit events go to target `mbr_auth::audit`. Metrics sit behind `otel`, labelled only with provider id, outcome and rule kind. Startup requirement audit at info (FR-021). |
| Smallest valid solution / new-crate rule | JUSTIFIED | See Complexity Tracking. Google is a preset of `mbr-auth-oidc`, not a new crate. |

**Post-design re-check (after Phase 1)**: PASS. Two deliberate deviations are recorded below. One is the audit log naming the handler path rather than the route pattern (R5). The other is breaking the `Identity`/`ClaimsConfig` struct literals (R2). Neither violates a principle.

## Project Structure

### Documentation (this feature)

```text
specs/016-auth-provider-macros/
├── plan.md
├── research.md
├── data-model.md
├── quickstart.md
├── contracts/
│   ├── declaration-macro.md   # #[auth_providers] grammar, generated items, compile errors
│   ├── guard-macros.md        # #[require_*] grammar, Guard/RequireLayer, 401/403 bodies
│   ├── provider-env.md        # <ID>_<SETTING> variables per kind, error aggregation
│   └── http-approval.md       # approval_required flow, x-auth-approval header, codes, audit
└── tasks.md                   # /speckit-tasks
```

### Source Code (repository root)

```text
crates/
├── mbr-auth-core/src/
│   ├── memberships.rs        # NEW: RoleScope, ScopedRole, GroupPath, Memberships, MembershipMapping, caps
│   ├── requirement.rs        # NEW: Requirement (Role/Group/Any/All), evaluate(), Display for audit
│   ├── identity.rs           # + memberships field (serde default)
│   ├── claims.rs             # + ClaimsConfig.memberships; map_identity fills memberships; presets
│   ├── challenge.rs          # + ChallengeKind::{PasskeyApproval, ApprovalWindow}; ChallengeStore::peek (provided)
│   ├── provider.rs           # + PendingLogin.provider (serde default)
│   └── session/              # UserDirectory::{assigned, assign} (provided defaults); mem store impls
├── mbr-auth-oidc/src/        # + google preset (hd allow-list, email_verified), keycloak memberships preset
├── mbr-auth-oauth/src/       # + GitHub org/team → groups (opt-in); Discord map_guilds → groups + scoped roles
├── mbr-auth-passkeys/src/    # + approval_start / approval_finish (shared assertion verification)
├── mbr-auth-store-postgres/  # migrations/0003_auth_memberships_approvals.sql; assigned column; peek
├── mbr-auth-store-sqlite/    # same
├── mbr-auth-providers/       # NEW runtime crate
│   └── src/{lib.rs, spec.rs, load.rs, env.rs, error.rs}   # ProviderSpec, LoadedProviders, from_env loader
├── mbr-auth-macros/          # NEW proc-macro crate
│   ├── src/{lib.rs, declare.rs, guard.rs, approval.rs, parse.rs}
│   └── tests/{ui/*.rs, ui/*.stderr, trybuild.rs}
├── mbr-auth-axum/src/
│   ├── registry.rs           # NEW: ProviderRegistry inside AuthState; builder.providers(LoadedProviders)
│   ├── routes/{login,callback,providers}.rs   # per-provider paths, provider binding, listing
│   ├── guard.rs              # NEW: AuthedUser, Guard<R>, RequireLayer, membership resolution (session|bearer)
│   ├── approval/{mod,layer,handler,digest}.rs # NEW: check(), ApprovalLayer, Handler wrapper support
│   ├── audit.rs              # NEW: startup requirement audit (inventory + layer registrations)
│   └── metrics.rs            # NEW: otel counters (feature otel), no-op otherwise
└── mbr-auth-testkit/src/     # + keycloak boop-ninja claims fixture, approval helpers

packages/auth-client/src/approval.ts (+ approval.test.ts)    # withApproval()
apps/example-service/                                        # declaration + guarded + approval routes
docs/guides/auth-providers.md                                # user guide
```

**Structure Decision**: Libraries go in `crates/*`, the TS helper in `packages/auth-client`, and the example wiring in `apps/example-service` (constitution workspace layout). The proc-macro crate holds no runtime code. Generated paths point at `::mbr_auth_providers` (declaration) and `::mbr_auth_axum` (guards), and both crates re-export the macros, so a service depends on those two crates only.

## Complexity Tracking

| Violation | Why Needed | Simpler Alternative Rejected Because |
|-----------|------------|-------------------------------------|
| New crate `mbr-auth-macros` | Rust requires `proc-macro = true` crates to export only macros. | Cannot be a module or feature of an existing library crate. |
| New crate `mbr-auth-providers` | The generated loader must build OIDC and OAuth adapters (FR-002) without referencing an HTTP framework (FR-028). | `mbr-auth-core` may not depend on adapters (Principle I). `mbr-auth-axum` would make the registry framework-bound. |
| `Handler` wrapper struct for `#[require_approval]` | Body binding (FR-035) needs the raw body before the handler's own extractors run, without changing the route registration (SC-008). | An extractor cannot see the body and still leave it for a `Json<T>` argument. A global body-buffering layer taxes every route and fails at request time when forgotten. |
| `inventory` dependency | FR-021 asks for a startup audit of requirements declared on handlers that are only reachable through attribute macros. | A runtime registry would need a call per handler, which defeats the single-annotation goal (SC-008). |
| Breaking struct literals of `Identity` and `ClaimsConfig` | The new fields are required by FR-012/FR-013. Serialization stays compatible through `#[serde(default)]`. | `#[non_exhaustive]` now would break the same literals and every in-repo test. `Default` is added so `..Default::default()` keeps future additions cheap. |
