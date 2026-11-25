# Feature Specification: Declarative Auth Provider Wiring with Roles and Groups

**Feature Branch**: `016-auth-provider-macros`

**Created**: 2026-11-24

**Status**: Draft

**Input**: User description: "Declarative, macro-driven OAuth 2.0 / OIDC provider wiring for Axum/Tower services, with roles and groups integration. A new proc-macro crate (e.g. mbr-auth-macros) lets a service declare its identity providers once on a config struct (e.g. `#[auth_providers(github, discord, google, oidc(name = \"keycloak\"))]`) and generates the provider registry, env/config loading, and login/callback/logout route wiring on top of the existing mbr-auth-core port, mbr-auth-oauth (GitHub, Discord), and mbr-auth-oidc adapters, plugging into mbr-auth-axum with a one-call router/layer hook. Add a Google adapter. Keycloak is the first-class OIDC target: map realm roles, client roles, and groups claims into a normalized, provider-agnostic roles/groups model on the authenticated identity, with configurable claim mapping for other OIDC providers (and GitHub org/team, Discord guild/role where feasible). Provide Axum extractors and Tower layers / extractor guards for requiring roles or groups on routes. Misconfiguration should fail at compile time where possible and at startup with clear errors otherwise. Generated code must stay framework-agnostic in the macro crate; Axum/Tower is the only framework target. Actix is out of scope."

**Depends on**: 006-auth (`mbr-auth-core` identity provider port, `Identity`, `ClaimsConfig`/`RoleMapping`, `mbr-auth-oauth`, `mbr-auth-oidc`, `mbr-auth-axum` routes, extractors and `AuthState`), 002-config (env and `*_FILE` secret loading), 004-telemetry (spans and metrics), 005-server (router composition).

## Context

006-auth delivered the parts of a login: a provider port, GitHub and Discord OAuth adapters, a generic OIDC adapter, Axum routes and extractors, and a claims mapper with a Keycloak preset. Wiring them together is still manual, and two gaps show up in every consuming service:

1. **One provider per service.** `AuthState` holds a single browser login provider and the routes are `/auth/login` and `/auth/callback`. A service that offers "Sign in with Keycloak or GitHub" has to hand-build a second state and route tree.
2. **Roles are collapsed and groups are absent.** `RoleMapping` reads one claim and folds its values into `Owner | Admin | User`. The original role names, Keycloak client roles alongside realm roles, and group membership are not available to authorization code. Each service re-parses raw claims to get them.

This feature makes provider wiring declarative and gives the verified identity a normalized, provider-agnostic set of roles and groups that route guards can check. Keycloak is the primary target (`auth.boop.ninja`, realm `boop-ninja`, per 006-auth). Axum/Tower is the only framework target. The declaration and its generated registry stay framework-agnostic so a different framework adapter could be added later without changing the declaration.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Service author declares providers once and gets working login (Priority: P1)

A service author lists the identity providers the service offers, for example Keycloak and GitHub, in one declaration on the service's auth configuration type. They mount the generated auth routes into their router with one call. Each provider gets its own login and callback endpoint, its configuration loads from environment variables or mounted secret files under a predictable naming scheme, and the existing session, cookie and CSRF behaviour from 006-auth applies to all of them.

**Why this priority**: This is the core promise. Without it the feature has no value, and every other story builds on the generated registry.

**Independent Test**: Declare Keycloak and GitHub in an example service. Point both at test identity providers (HTTP mocks). Complete a login through each provider's endpoints and confirm a session is established and `/auth/me` reports the right provider and subject.

**Acceptance Scenarios**:

1. **Given** a configuration type declaring `keycloak` (OIDC) and `github`, with all required settings present in the environment, **When** the service starts and the generated auth routes are mounted, **Then** `GET <prefix>/keycloak/login` and `GET <prefix>/github/login` each redirect to their provider with state, PKCE (where the provider supports it) and nonce (OIDC) set.
2. **Given** a completed callback from either provider, **When** the callback handler runs, **Then** a session is created through the configured store, the session records which provider authenticated the user, and the redirect matches 006-auth's existing post-login behaviour.
3. **Given** a service that declares exactly one provider, **When** the routes are mounted, **Then** the 006-auth single-provider paths (`<prefix>/login`, `<prefix>/callback`) keep working, so existing services and redirect URIs do not change.
4. **Given** a declared provider, **When** an operator lists the service's available providers (for a login page), **Then** a provider listing endpoint returns each provider's identifier, display name and login URL, and never any secrets.

---

### User Story 2 - Authorization code reads Keycloak roles and groups without parsing claims (Priority: P1)

An application developer protects routes based on Keycloak realm roles, client roles and group membership. After login the authenticated identity carries normalized roles and groups. Each one keeps its original name and its source (realm, client and which client, or group path). Handlers and guards check these directly, and the coarse `Owner | Admin | User` role from 006-auth still works.

**Why this priority**: Roles and groups integration is an explicit requirement. Keycloak is the primary issuer, and services currently re-parse raw claims to get this data.

**Independent Test**: Feed a Keycloak token whose claims include `realm_access.roles`, `resource_access["<client>"].roles` and `groups`. Confirm the identity exposes every role and group with its source, and confirm the coarse role mapping gives the same result 006-auth gives today for the same claims.

**Acceptance Scenarios**:

1. **Given** Keycloak claims `realm_access.roles = ["offline_access", "keel-admin"]`, `resource_access["keel"].roles = ["deployer"]` and `groups = ["/ops", "/ops/oncall"]`, **When** the identity is built with the Keycloak preset, **Then** it carries realm roles `offline_access` and `keel-admin`, client role `deployer` scoped to client `keel`, and groups `/ops` and `/ops/oncall`.
2. **Given** the same claims and a 006-auth `RoleMapping` with `admin: ["keel-admin"]`, **When** the identity is built, **Then** the coarse role is `Admin`, unchanged from 006-auth behaviour.
3. **Given** a Keycloak client that emits groups without a leading slash (full-path mapping off), **When** the identity is built, **Then** groups are still recognized, and matching treats `ops` and `/ops` as the same top-level group.
4. **Given** claims missing the roles or groups claim entirely, **When** the identity is built, **Then** the corresponding sets are empty and login succeeds, unless a `required` membership rule is configured, in which case login is rejected with 006-auth's existing `NotAMember` error.

---

### User Story 3 - Route author requires a role or group on a route (Priority: P1)

A route author marks individual routes or whole route groups as requiring a role, a client role, a group, or a combination ("any of" / "all of"). Unauthenticated requests get 401 with the login hint. Authenticated requests that lack the membership get 403 with a stable error code. The check works on browser sessions and on bearer-token requests.

**Why this priority**: Roles and groups only matter if they can gate routes. Together with Stories 1 and 2 this makes the minimum viable feature.

**Independent Test**: Mount three routes requiring a realm role, a client role and a group respectively. Call each with a session lacking the membership (expect 403), with one having it (expect 200), and with no session (expect 401).

**Acceptance Scenarios**:

1. **Given** a route requiring realm role `keel-admin`, **When** a user whose identity lacks that role calls it, **Then** the response is 403 with error code `insufficient_role` and no detail about which roles the user holds.
2. **Given** a route group requiring "any of" groups `/ops` or `/sre`, **When** a user in `/ops/oncall` calls it, **Then** access is granted only if subgroup inheritance is enabled for that rule. The default is that subgroup membership satisfies a parent-group requirement, matching Keycloak's group hierarchy semantics.
3. **Given** a route requiring client role `deployer` on client `keel`, **When** a user holds realm role `deployer` but not the client role, **Then** access is denied. Realm and client roles with the same name are distinct.
4. **Given** a protected route and no session or bearer token, **When** it is called, **Then** the response is 401 with 006-auth's `loginUrl` hint.
5. **Given** a requirement whose role name is misspelled, **When** the service compiles, **Then** nothing can catch it at compile time, because role names come from the provider at runtime. Requirements are therefore logged at startup, so operators can compare them against the realm.

---

### User Story 4 - Misconfiguration fails early with a clear message (Priority: P2)

A service author who declares an unknown provider, gives two providers the same identifier, or omits a required option gets a compile error pointing at the declaration. An operator who deploys without a required setting (client ID, client secret, issuer URL) gets a startup failure that names every missing variable at once. The service never starts half-configured.

**Why this priority**: Fast, precise feedback is most of the value of a declarative layer, but the feature still works without the polish.

**Independent Test**: Compile-fail tests for bad declarations. A startup test with an environment missing two variables, asserting a single error that lists both variable names and their `*_FILE` alternatives.

**Acceptance Scenarios**:

1. **Given** a declaration naming an unsupported provider (e.g. `gitlub`), **When** the crate compiles, **Then** compilation fails with an error on that token listing the supported provider names.
2. **Given** two providers that resolve to the same identifier, **When** the crate compiles, **Then** compilation fails pointing at the duplicate.
3. **Given** an OIDC provider declared without a name, **When** the crate compiles, **Then** compilation fails, because generic OIDC providers must be named so their routes and settings are unambiguous.
4. **Given** missing `KEYCLOAK_CLIENT_SECRET` and `GITHUB_CLIENT_ID`, **When** the service starts, **Then** it exits non-zero with one error naming both variables (and the `_FILE` variants), and no secret values appear in the output.
5. **Given** an OIDC issuer whose discovery document cannot be fetched at startup, **When** the service starts, **Then** behaviour follows 006-auth's existing discovery policy, and the error names the provider and issuer.

---

### User Story 5 - Service offers Google sign-in (Priority: P2)

A service author adds `google` to the declaration and users can sign in with a Google account. The identity carries a verified email, the subject and the display name. Optionally, sign-in can be restricted to one or more hosted domains.

**Why this priority**: The user chose Google as a default provider. It is a separate adapter and does not block the Keycloak path.

**Independent Test**: Against a mocked Google authorization and token endpoint, complete a login and confirm the identity fields. With a hosted-domain restriction set, confirm a login from another domain is rejected.

**Acceptance Scenarios**:

1. **Given** `google` declared and configured, **When** a user completes Google sign-in, **Then** the identity has the Google subject, verified email and name, and the issuer is Google's.
2. **Given** an allowed hosted domain `example.com`, **When** a user from `gmail.com` signs in, **Then** login is rejected with `NotAMember`, and the check uses the verified hosted-domain claim, not the email suffix.
3. **Given** a Google account whose email is not verified, **When** it signs in, **Then** the email is not recorded on the identity.

---

### User Story 6 - GitHub and Discord memberships become groups and roles (Priority: P3)

A service author opts in to mapping GitHub organization and team membership, or Discord guild membership and guild roles, into the same normalized groups and roles model. Guards written for Keycloak groups work unchanged for these providers.

**Why this priority**: Useful for community and OSS services, but it requires extra provider scopes and extra API calls, and Keycloak is the main target.

**Independent Test**: With mocked GitHub org/team endpoints and a Discord guild-member endpoint, sign in and confirm the identity's groups and roles, then confirm a group guard works the same as with Keycloak.

**Acceptance Scenarios**:

1. **Given** GitHub membership mapping enabled for org `acme`, **When** a user who is in team `acme/platform` signs in, **Then** the identity has groups `acme` and `acme/platform`.
2. **Given** Discord mapping enabled for guild `G`, **When** a member of `G` holding guild role `Moderator` signs in, **Then** the identity has group `G` and role `Moderator` scoped to guild `G`.
3. **Given** membership mapping enabled but the user declined the extra scope, **When** they sign in, **Then** login succeeds with empty memberships unless a `required` rule applies, and a warning is recorded.
4. **Given** membership mapping disabled (the default), **When** a user signs in, **Then** no extra scopes are requested and no extra provider calls are made.

---

### Edge Cases

- A user signs in with GitHub, then with Keycloak, using the same email. Identities stay separate, keyed by provider and subject. This feature does not link accounts.
- The provider's role or group list changes mid-session. Memberships are captured at login and refreshed only when tokens are refreshed or the user signs in again. 006-auth's `authz_epoch` invalidation still forces re-authentication.
- A token carries a very large group list (hundreds of groups). Identity construction stays bounded. A configurable cap applies, and when it truncates, a warning is logged. Truncation never grants access.
- A Keycloak role name collides between realm and client scope. They remain distinct (Story 3, scenario 3).
- A provider identifier collides with an existing auth route segment (`passkeys`, `me`, `logout`). Compilation is rejected.
- A callback arrives for a provider other than the one that started the flow (state mismatch). It is rejected as CSRF/state failure.
- A provider is declared but disabled at runtime by configuration. Its routes return 404 and it is omitted from the provider listing. The service still starts if at least one provider is enabled, and startup fails if none are.
- Bearer-token requests (resource-server mode from 006-auth) carry Keycloak tokens. Roles and groups are extracted from the access token claims with the same mapping, so guards behave the same as for sessions.

## Requirements *(mandatory)*

### Functional Requirements

**Declaration and generated registry**

- **FR-001**: The workspace MUST provide a declarative way to list a service's identity providers once on a configuration type. Supported provider kinds: `github`, `discord`, `google` and named `oidc` (any number, each with a unique name). `keycloak` MUST be available as a named OIDC preset that applies the Keycloak claims mapping by default.
- **FR-002**: The declaration MUST generate a provider registry describing every declared provider (identifier, display name, kind) and a loader that builds each provider from configuration. The generated registry MUST NOT reference any HTTP framework types.
- **FR-003**: Provider settings MUST load from environment variables named `<PROVIDER_ID>_<SETTING>` (e.g. `KEYCLOAK_ISSUER_URL`, `GITHUB_CLIENT_ID`) with `*_FILE` alternatives for secrets, following 002-config conventions. Per-provider overrides MAY be given in the declaration. Secrets MUST be held as redacting secret types end to end.
- **FR-004**: Configuration loading MUST collect every missing or invalid setting across all providers and report them together in one error, naming variables but never printing secret values.
- **FR-005**: Invalid declarations MUST fail at compile time with a diagnostic on the offending token. This covers unknown provider kinds, duplicate identifiers, unnamed OIDC providers, identifiers that are not URL-safe, and identifiers that collide with reserved auth route segments.
- **FR-006**: Each provider MUST be enableable or disableable at runtime through configuration without recompiling. Startup MUST fail if no declared provider is enabled.

**Axum/Tower integration**

- **FR-007**: `mbr-auth-axum` MUST accept a provider registry, supporting multiple browser login providers, and expose one call that returns the auth router for all enabled providers.
- **FR-008**: With more than one provider, routes MUST be `<prefix>/<provider_id>/login` and `<prefix>/<provider_id>/callback`. With exactly one provider, the 006-auth paths `<prefix>/login` and `<prefix>/callback` MUST remain available. Logout, `/me` and passkey routes are shared and unchanged.
- **FR-009**: The router MUST expose a provider listing endpoint returning, for each enabled provider, its identifier, display name and login URL, with no secrets.
- **FR-010**: Login state MUST bind the flow to the provider that started it. A callback carrying state issued for a different provider MUST be rejected.
- **FR-011**: The session MUST record which provider authenticated it, and `/me` MUST report that provider's identifier.

**Roles and groups model**

- **FR-012**: The core identity MUST carry, in addition to the existing coarse roles: a set of **roles**, each with a name and a scope (provider-wide/realm, or a named resource such as a Keycloak client, Discord guild, or GitHub org), and a set of **groups**, each a hierarchical path. These additions MUST be backward compatible with 006-auth's `Identity` serialization: sessions stored before this feature MUST still load.
- **FR-013**: Claims mapping MUST be configurable per provider: one or more claim paths for realm-scoped roles, client-scoped roles (with the client identifier), and groups. The Keycloak preset MUST map `realm_access.roles`, `resource_access[<client_id>].roles` for the service's own client (and optionally other listed clients), and `groups`.
- **FR-014**: Group paths MUST be normalized so that `ops` and `/ops` are equal. A requirement on a parent group MUST be satisfied by membership of any subgroup unless a rule opts out of inheritance.
- **FR-015**: The existing coarse `Owner | Admin | User` mapping and `required` membership rule from 006-auth MUST keep producing identical results for identical claims.
- **FR-016**: Identity construction MUST cap the number of roles and groups kept (configurable, default 256 each), logging a warning when it truncates. Truncation MUST never add access.
- **FR-017**: Roles and groups MUST be extracted the same way for browser sessions and for bearer-token (resource-server) requests.

**Guards**

- **FR-018**: Route authors MUST be able to require, on a single route or a route group: a role (optionally scoped), a group, or "any of" / "all of" combinations of these.
- **FR-019**: A failed requirement MUST answer 401 with the 006-auth `loginUrl` hint when unauthenticated, and 403 with stable error codes `insufficient_role` / `insufficient_group` when authenticated. Responses MUST NOT reveal which roles or groups the caller holds.
- **FR-020**: An extractor MUST give handlers the authenticated identity, including roles, groups and authenticating provider, without the handler reading raw claims.
- **FR-021**: At startup the service MUST log every declared route requirement (route pattern, required roles and groups) at info level so operators can audit them against the identity provider.

**Additional providers and memberships**

- **FR-022**: A Google adapter MUST support sign-in via OIDC (discovery, authorization code with PKCE, ID token verification). It MUST record email only when the provider marks it verified, and it MUST support an optional allow-list of hosted domains checked against the verified hosted-domain claim.
- **FR-023**: GitHub org and team membership mapping MUST be opt-in per provider. When enabled, the needed extra scope is requested and memberships become groups (`<org>`, `<org>/<team>`). Mapping MAY be limited to listed organizations.
- **FR-024**: Discord guild membership mapping MUST be opt-in per guild. When enabled, membership of a listed guild becomes a group and the member's guild roles become roles scoped to that guild.
- **FR-025**: When membership mapping is disabled (the default), adapters MUST NOT request extra scopes or make extra provider calls.

**Cross-cutting**

- **FR-026**: Login, callback, membership lookup and guard decisions MUST emit tracing spans and OpenTelemetry metrics (logins by provider and outcome, guard denials by rule). Subjects, emails, roles and groups MUST NOT appear as metric labels.
- **FR-027**: All new behaviour MUST be testable offline with mocked identity providers. Compile-failure behaviour MUST be covered by compile-fail tests.
- **FR-028**: Actix-web and any framework other than Axum/Tower are out of scope. Nothing in the declaration or the registry may make adding one later require changing a service's declaration.

### Key Entities

- **Provider declaration**: the service author's list of providers: kind, identifier, display name, preset, per-provider overrides. Checked at compile time.
- **Provider registry**: the generated, framework-agnostic description of declared providers and the loader that builds them from configuration.
- **Provider settings**: per-provider runtime configuration (client ID, client secret, issuer, scopes, enabled flag, membership mapping options), loaded from env or secret files.
- **Identity** (extended from 006-auth): subject, issuer, authenticating provider, email, display name, coarse roles, scoped roles, groups, raw claims.
- **Scoped role**: a role name plus its scope (realm/provider-wide, or a named resource such as a Keycloak client, Discord guild or GitHub org).
- **Group**: a normalized hierarchical path, e.g. `/ops/oncall`.
- **Claims mapping**: per-provider rules locating roles, client roles and groups in claims, plus caps and the 006-auth coarse `RoleMapping`.
- **Access requirement**: a rule attached to a route or route group: a role, group or any/all combination, with an inheritance option for groups.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: A developer adds Keycloak plus one social provider to a fresh example service, with working login and one role-guarded route, in under 30 lines of service code and under 15 minutes using only the crate docs.
- **SC-002**: Adding or removing a provider in an existing service needs a change to only the declaration and the deployment's environment. No route, handler or guard code changes.
- **SC-003**: 100% of the invalid declarations listed in FR-005 are rejected at compile time by compile-fail tests, and the diagnostic points at the offending token.
- **SC-004**: A deployment missing any number of required settings fails at startup with one message naming all of them. No secret value appears in any log line or error, which the tests check.
- **SC-005**: For a recorded set of Keycloak claims from the `boop-ninja` realm, the coarse roles match 006-auth's results exactly, and all realm roles, client roles and groups are present on the identity.
- **SC-006**: Every guard scenario in Story 3 passes for both browser sessions and bearer tokens, and no 403 response body contains the caller's roles or groups.
- **SC-007**: At least one sibling repo service using Keycloak login can switch to the declaration with a diff that only removes code (constitution "done" criterion), keeping existing redirect URIs (single-provider paths).

## Assumptions

- Keycloak at `auth.boop.ninja`, realm `boop-ninja`, remains the primary OIDC issuer, and its client is configured to emit `groups` (group membership mapper) and `resource_access` client roles in tokens. Configuring the Keycloak realm itself is outside this feature.
- Google is integrated as an OIDC provider (it publishes discovery), reusing the 006-auth OIDC machinery rather than a new protocol stack.
- Account linking across providers, user provisioning, and authorization policy engines (Cedar, `Caller.can`) stay out of scope. This feature stops at identity, roles, groups and route guards, consistent with 006-auth.
- Role and group names are only known at runtime (they come from the identity provider), so they cannot be validated at compile time. FR-021's startup audit log is the mitigation.
- Memberships reflect the token or provider state at login or token refresh. Live membership revocation is handled by existing session invalidation (`authz_epoch`, session lifetimes), not by per-request provider calls.
- The default cap of 256 roles and 256 groups is enough for realistic realms. Operators can raise it.
- The existing 006-auth store, cookie, CSRF, session-policy and passkey behaviour is reused unchanged.
- Actix support is not planned. If it ever is, it will be its own spec adding a framework adapter over the same registry.
