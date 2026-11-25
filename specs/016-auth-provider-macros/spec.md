# Feature Specification: Declarative Auth Provider Wiring with Roles, Groups and Passkey Approval

**Feature Branch**: `016-auth-provider-macros`

**Created**: 2026-11-24

**Status**: Draft

**Revised**: 2026-11-24 (revision 2: passkey sign-in in the declaration, and opt-in per-route passkey approval)

**Input**: User description: "Declarative, macro-driven OAuth 2.0 / OIDC provider wiring for Axum/Tower services, with roles and groups integration. A new proc-macro crate (e.g. mbr-auth-macros) lets a service declare its identity providers once on a config struct (e.g. `#[auth_providers(github, discord, google, oidc(name = \"keycloak\"))]`) and generates the provider registry, env/config loading, and login/callback/logout route wiring on top of the existing mbr-auth-core port, mbr-auth-oauth (GitHub, Discord), and mbr-auth-oidc adapters, plugging into mbr-auth-axum with a one-call router/layer hook. Add a Google adapter. Keycloak is the first-class OIDC target: map realm roles, client roles, and groups claims into a normalized, provider-agnostic roles/groups model on the authenticated identity, with configurable claim mapping for other OIDC providers (and GitHub org/team, Discord guild/role where feasible). Provide Axum extractors and Tower layers / extractor guards for requiring roles or groups on routes. Misconfiguration should fail at compile time where possible and at startup with clear errors otherwise. Generated code must stay framework-agnostic in the macro crate; Axum/Tower is the only framework target. Actix is out of scope."

**Revision 2 input**: "Also support through axum password less/ passkey authentication and like per route approval through pass key if we can as an optional macros"

**Depends on**: 006-auth (`mbr-auth-core` identity provider port, `Identity`, `ClaimsConfig`/`RoleMapping`, `mbr-auth-oauth`, `mbr-auth-oidc`, `mbr-auth-axum` routes, extractors and `AuthState`), 002-config (env and `*_FILE` secret loading), 004-telemetry (spans and metrics), 005-server (router composition).

## Context

006-auth delivered the parts of a login: a provider port, GitHub and Discord OAuth adapters, a generic OIDC adapter, Axum routes and extractors, and a claims mapper with a Keycloak preset. Wiring them together is still manual, and two gaps show up in every consuming service:

1. **One provider per service.** `AuthState` holds a single browser login provider and the routes are `/auth/login` and `/auth/callback`. A service that offers "Sign in with Keycloak or GitHub" has to hand-build a second state and route tree.
2. **Roles are collapsed and groups are absent.** `RoleMapping` reads one claim and folds its values into `Owner | Admin | User`. The original role names, Keycloak client roles alongside realm roles, and group membership are not available to authorization code. Each service re-parses raw claims to get them.

A third gap: 006-auth ships passkey sign-in, but it is wired separately from providers, and it only ever authenticates a whole session. A logged-in session that is hijacked, or left open on a shared machine, can perform any action. There is no way to say "this route needs the user to confirm with their passkey right now."

This feature makes provider wiring declarative and gives the verified identity a normalized, provider-agnostic set of roles and groups that route guards can check. Passkeys become a first-class entry in the declaration, and routes can opt in to per-request passkey approval. Keycloak is the primary target (`auth.boop.ninja`, realm `boop-ninja`, per 006-auth). Axum/Tower is the only framework target. The declaration and its generated registry stay framework-agnostic so a different framework adapter could be added later without changing the declaration.

## Clarifications

### Session 2026-11-24

- Q: How should route requirements (roles, groups, passkey approval) be written on Axum handlers? → A: Optional attribute macros on handler functions that expand to extractors; plain extractor types and Tower layers stay public for authors who skip macros.
- Q: Where should a passkey sign-in get its roles and groups from? → A: A snapshot of the roles and groups from the user's most recent provider sign-in, stored in the user directory, plus any the service assigns itself.
- Q: Should a per-request passkey approval also be tied to the request body by default? → A: Yes. For non-GET requests the approval covers a digest of the body, buffered up to 1 MiB (configurable); larger bodies are rejected unless the route opts out of body binding.
- Q: Which way should the provider declaration look? → A: An attribute on a unit struct, e.g. `#[auth_providers(oidc(name = "keycloak", preset = keycloak), github, google, passkeys)] pub struct Auth;`, generating the registry, a settings loader and a router constructor.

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

### User Story 7 - Service offers passwordless passkey sign-in from the same declaration (Priority: P2)

A service author adds `passkeys` to the same declaration that lists the identity providers. Passkey registration, sign-in and management routes, the relying-party settings and the passkey store wiring come with the one router call from Story 1. A service may declare passkeys alone (passwordless only, no external identity provider) or alongside providers. In the second case, a user who first signed in with Keycloak can register a passkey and later use it instead.

**Why this priority**: Passkeys are the owner's preferred primary credential (006-auth), and Story 8 depends on them. The ceremonies already exist in 006-auth, so the work is wiring.

**Independent Test**: An example service that declares only `passkeys` registers a passkey with a virtual authenticator, signs out, signs back in with it, and `/auth/me` reports the passkey as the sign-in method. A second example declares `keycloak` and `passkeys` and shows a Keycloak user registering a passkey and signing in with it.

**Acceptance Scenarios**:

1. **Given** a declaration with only `passkeys`, **When** the service starts with relying-party ID and origin configured, **Then** the 006-auth passkey routes are mounted, the provider listing shows passkeys as an available sign-in method, and no external provider settings are required.
2. **Given** a declaration with `passkeys` but a relying-party ID that is not a registrable suffix of the configured origin, **When** the service starts, **Then** it fails with an error naming both settings.
3. **Given** a user who signed in with Keycloak and then registered a passkey, **When** they later sign in with the passkey, **Then** they get the same user identity, with the roles and groups stored for that user at their last provider sign-in, and the session records `passkey` as the authenticating method.
4. **Given** a passkey-only service, **When** a route requires a role or group, **Then** the requirement is checked against roles and groups the service assigns to users itself (through the user directory), because there is no provider to supply them.
5. **Given** a service that does not declare `passkeys`, **When** it is built, **Then** none of the passkey code or dependencies are compiled in.

---

### User Story 8 - Route author requires passkey approval for a sensitive action (Priority: P2)

A route author marks a sensitive route ("delete project", "rotate secret", "approve deploy") as needing passkey approval. Being signed in is not enough for these routes: the user must confirm this specific request with a passkey assertion (user verification required). The approval covers the exact action (method, route, and the request's significant content), can be used once, and expires quickly. Optionally a route accepts a recent approval for a short window instead, so a burst of related actions needs one confirmation. Approval works for users who signed in with any method, including Keycloak, as long as they have a registered passkey.

**Why this priority**: The user asked for it explicitly ("if we can"). It is feasible with the existing WebAuthn ceremonies and challenge store, and it materially reduces the damage from a stolen session. It is optional per route.

**Independent Test**: Mount a route requiring approval. Call it with a signed-in session and no approval (expect 403 `approval_required` with a challenge), complete the assertion with a virtual authenticator, retry with the approval (expect 200), replay the same approval (expect 403), and use the approval on a different route or with changed request content (expect 403).

**Acceptance Scenarios**:

1. **Given** a route requiring passkey approval and a signed-in user with a registered passkey, **When** they call it without an approval, **Then** the response is 403 with error code `approval_required` and a WebAuthn challenge restricted to that user's credentials. Nothing about the action is executed.
2. **Given** that challenge, **When** the user completes a passkey assertion with user verification and resubmits the same request with the resulting approval, **Then** the request runs once, and the approval is consumed.
3. **Given** a consumed or expired approval, **When** it is presented again, **Then** the response is 403 `approval_invalid` and the action does not run.
4. **Given** an approval obtained for `DELETE /projects/42`, **When** it is presented on `DELETE /projects/43` or on a different route, or with different significant request content, **Then** it is rejected. Approvals are bound to the action they were issued for.
5. **Given** an approval obtained in one session, **When** it is presented from another session (even of the same user), **Then** it is rejected.
6. **Given** a route configured with a 5-minute approval window, **When** the user approved any window-mode route within the last 5 minutes in this session, **Then** the request proceeds without a new ceremony. After the window it requires approval again.
7. **Given** a signed-in user with no registered passkey, **When** they call a route requiring approval, **Then** the response is 403 `passkey_required` with a hint to the passkey registration route. The route never falls back to running unapproved.
8. **Given** a bearer-token (machine) request to a route requiring approval, **When** it arrives, **Then** it is rejected with 403 `approval_required`, because machine credentials cannot approve. A route may explicitly exempt bearer callers holding a listed role, and that exemption is logged at startup.
9. **Given** an approved request, **When** it completes, **Then** an audit record is emitted naming the user, the credential used, the action and the outcome.
10. **Given** a browser application using the shared TypeScript auth client, **When** a request returns `approval_required`, **Then** the client can run the passkey prompt and retry the request with the approval in one call.

---

### Edge Cases

- A user signs in with GitHub, then with Keycloak, using the same email. Identities stay separate, keyed by provider and subject. This feature does not link accounts.
- The provider's role or group list changes mid-session. Memberships are captured at login and refreshed only when tokens are refreshed or the user signs in again. 006-auth's `authz_epoch` invalidation still forces re-authentication.
- A token carries a very large group list (hundreds of groups). Identity construction stays bounded. A configurable cap applies, and when it truncates, a warning is logged. Truncation never grants access.
- A Keycloak role name collides between realm and client scope. They remain distinct (Story 3, scenario 3).
- A provider identifier collides with an existing auth route segment (`passkeys`, `me`, `logout`). Compilation is rejected.
- A callback arrives for a provider other than the one that started the flow (state mismatch). It is rejected as CSRF/state failure.
- A provider is declared but disabled at runtime by configuration. Its routes return 404 and it is omitted from the provider listing. The service still starts if at least one provider is enabled, and startup fails if none are.
- Two approval-required requests are made in parallel with one approval. Exactly one succeeds. Consumption is atomic.
- An approval challenge is started but never finished. It expires with the 006-auth challenge TTL and leaves nothing behind.
- The authenticator reports a sign count that did not increase (possible cloned key) during an approval. The approval is refused, using the same rule as 006-auth sign-in.
- A user deletes their only passkey while holding a window-mode approval. The window ends immediately.
- A request requiring approval has a large body (file upload). By default the approval binds to method, matched route, path parameters and a digest of a body up to 1 MiB. Larger bodies get 413 unless the route opts out of body binding (logged at startup).
- Bearer-token requests (resource-server mode from 006-auth) carry Keycloak tokens. Roles and groups are extracted from the access token claims with the same mapping, so guards behave the same as for sessions.

## Requirements *(mandatory)*

### Functional Requirements

**Declaration and generated registry**

- **FR-001**: The workspace MUST provide an attribute macro placed on a unit struct that lists a service's identity providers once (e.g. `#[auth_providers(oidc(name = "keycloak", preset = keycloak), github, google, passkeys)] pub struct Auth;`). The struct gains a settings loader (from environment) and a router constructor. Supported provider kinds: `github`, `discord`, `google` and named `oidc` (any number, each with a unique name). `keycloak` MUST be available as a named OIDC preset that applies the Keycloak claims mapping by default.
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

- **FR-018**: Route authors MUST be able to require, through optional attribute macros on handler functions (e.g. `#[require_role(realm = "keel-admin")]`, `#[require_group("/ops")]`) or through the equivalent public extractor types and Tower layers (for route groups and authors who skip macros), on a single route or a route group: a role (optionally scoped), a group, or "any of" / "all of" combinations of these.
- **FR-019**: A failed requirement MUST answer 401 with the 006-auth `loginUrl` hint when unauthenticated, and 403 with stable error codes `insufficient_role` / `insufficient_group` when authenticated. Responses MUST NOT reveal which roles or groups the caller holds.
- **FR-020**: An extractor MUST give handlers the authenticated identity, including roles, groups and authenticating provider, without the handler reading raw claims.
- **FR-021**: At startup the service MUST log every declared route requirement (route pattern, required roles and groups) at info level so operators can audit them against the identity provider.

**Additional providers and memberships**

- **FR-022**: A Google adapter MUST support sign-in via OIDC (discovery, authorization code with PKCE, ID token verification). It MUST record email only when the provider marks it verified, and it MUST support an optional allow-list of hosted domains checked against the verified hosted-domain claim.
- **FR-023**: GitHub org and team membership mapping MUST be opt-in per provider. When enabled, the needed extra scope is requested and memberships become groups (`<org>`, `<org>/<team>`). Mapping MAY be limited to listed organizations.
- **FR-024**: Discord guild membership mapping MUST be opt-in per guild. When enabled, membership of a listed guild becomes a group and the member's guild roles become roles scoped to that guild.
- **FR-025**: When membership mapping is disabled (the default), adapters MUST NOT request extra scopes or make extra provider calls.

**Cross-cutting**

- **FR-026**: Login, callback, membership lookup, approval and guard decisions MUST emit tracing spans and OpenTelemetry metrics (logins by provider and outcome, guard denials by rule). Subjects, emails, roles and groups MUST NOT appear as metric labels.
- **FR-027**: All new behaviour MUST be testable offline with mocked identity providers. Compile-failure behaviour MUST be covered by compile-fail tests.
- **FR-028**: Actix-web and any framework other than Axum/Tower are out of scope. Nothing in the declaration or the registry may make adding one later require changing a service's declaration.

**Passkeys in the declaration**

- **FR-029**: The declaration MUST accept `passkeys` as an entry, alone or with providers. Declaring it MUST mount the 006-auth passkey routes, load relying-party settings (ID, name, allowed origins) from configuration under the same naming rules as FR-003, and wire the passkey and challenge stores through the same one-call router as FR-007. A service that does not declare `passkeys` MUST NOT compile passkey code.
- **FR-030**: Passkey sign-in MUST produce the same identity shape as provider sign-in. The identity's roles and groups come from the user directory: a snapshot of the scoped roles and groups recorded at the user's most recent provider sign-in (replaced on every provider sign-in), merged with any roles and groups the service assigned itself. The Postgres and SQLite stores MUST persist this snapshot with an additive migration. The session MUST record `passkey` as the authenticating method.
- **FR-031**: The provider listing endpoint (FR-009) MUST include passkeys as a sign-in method when declared.
- **FR-032**: Startup MUST fail when the relying-party ID is not a registrable suffix of every allowed origin, naming the settings.

**Per-route passkey approval** (opt-in)

- **FR-033**: Route authors MUST be able to require passkey approval on a single route or route group (optional `#[require_approval]` / `#[require_approval(window = "5m")]` handler attribute, or the equivalent extractor and Tower layer), in one of two modes: **per-request** (default: each request needs its own approval) or **window** (an approval in this session within a configured duration, at most 15 minutes, satisfies the requirement). Approval requirements MUST compose with role and group requirements; roles and groups are checked first.
- **FR-034**: An unapproved request MUST be answered 403 `approval_required` with a WebAuthn assertion challenge limited to the caller's own credentials, with user verification required. The handler MUST NOT run.
- **FR-035**: A per-request approval MUST be bound to the session, the user, and the action: HTTP method, matched route, path parameters and, for non-GET requests, a digest of the request body. The body is buffered for digesting up to 1 MiB by default (configurable per route); a larger body is rejected with 413 unless the route opts out of body binding, in which case the opt-out is logged at startup. Routes MAY narrow or widen what counts as significant. An approval MUST be rejected for any other action, session or user.
- **FR-036**: Approvals MUST be single-use, consumed atomically so concurrent replays cannot both succeed, and expire unused after a short TTL (default 2 minutes, configurable up to 10).
- **FR-037**: Approval ceremonies MUST apply the same assertion checks as 006-auth passkey sign-in (user verification, origin, relying-party ID, sign-count regression).
- **FR-038**: A signed-in user with no passkey MUST get 403 `passkey_required` with the registration route as a hint. No route requiring approval may run unapproved for any caller, except bearer callers covered by an explicit, startup-logged exemption (FR-039).
- **FR-039**: Bearer-token requests MUST be rejected from approval-required routes unless the route explicitly exempts bearer callers holding listed roles. Every exemption MUST be logged at startup alongside FR-021's requirement audit.
- **FR-040**: Every approval decision (granted, consumed, rejected, expired) MUST emit an audit event with the user, credential ID, action and outcome, and MUST NOT include request bodies or secrets.
- **FR-041**: The shared TypeScript auth client MUST provide a helper that, given a request that came back `approval_required`, runs the passkey prompt and retries the request with the approval attached, surfacing cancellation as a distinct, non-error outcome.
- **FR-042**: Passkey approval MUST be available without the provider declaration (usable by a service that wires 006-auth by hand). Declaring it in the declaration MUST be optional. Approval requirements MUST stay usable on any route regardless of how the user signed in.

### Key Entities

- **Provider declaration**: the service author's list of providers, written as an attribute on a unit struct: kind, identifier, display name, preset, per-provider overrides. Checked at compile time.
- **Membership snapshot**: the scoped roles and groups recorded for a user at their most recent provider sign-in, stored in the user directory and reused by passkey sign-in.
- **Provider registry**: the generated, framework-agnostic description of declared providers and the loader that builds them from configuration.
- **Provider settings**: per-provider runtime configuration (client ID, client secret, issuer, scopes, enabled flag, membership mapping options), loaded from env or secret files.
- **Identity** (extended from 006-auth): subject, issuer, authenticating provider, email, display name, coarse roles, scoped roles, groups, raw claims.
- **Scoped role**: a role name plus its scope (realm/provider-wide, or a named resource such as a Keycloak client, Discord guild or GitHub org).
- **Group**: a normalized hierarchical path, e.g. `/ops/oncall`.
- **Claims mapping**: per-provider rules locating roles, client roles and groups in claims, plus caps and the 006-auth coarse `RoleMapping`.
- **Access requirement**: a rule attached to a route or route group: a role, group or any/all combination, with an inheritance option for groups, and optionally a passkey approval requirement.
- **Approval requirement**: a per-route rule: mode (per-request or window), window length, what request content is significant, and any bearer exemption.
- **Approval**: a single-use, short-lived grant created by a verified passkey assertion, bound to a user, session, credential and action digest. Consumed on use.
- **Authentication method**: how a session was established: a named provider, or `passkey`.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: A developer adds Keycloak plus one social provider to a fresh example service, with working login and one role-guarded route, in under 30 lines of service code and under 15 minutes using only the crate docs.
- **SC-002**: Adding or removing a provider in an existing service needs a change to only the declaration and the deployment's environment. No route, handler or guard code changes.
- **SC-003**: 100% of the invalid declarations listed in FR-005 are rejected at compile time by compile-fail tests, and the diagnostic points at the offending token.
- **SC-004**: A deployment missing any number of required settings fails at startup with one message naming all of them. No secret value appears in any log line or error, which the tests check.
- **SC-005**: For a recorded set of Keycloak claims from the `boop-ninja` realm, the coarse roles match 006-auth's results exactly, and all realm roles, client roles and groups are present on the identity.
- **SC-006**: Every guard scenario in Story 3 passes for both browser sessions and bearer tokens, and no 403 response body contains the caller's roles or groups.
- **SC-008**: A route author makes an existing route require passkey approval with one annotation and no handler change. The browser client gains approval with one helper call.
- **SC-009**: In tests, 100% of replayed, cross-route, cross-session, altered-content and expired approvals are rejected. Of N concurrent requests sharing one approval, exactly one runs.
- **SC-010**: A passkey-only example service with no external identity provider configured supports registration, sign-in and approval end to end in Playwright with a virtual authenticator.
- **SC-007**: At least one sibling repo service using Keycloak login can switch to the declaration with a diff that only removes code (constitution "done" criterion), keeping existing redirect URIs (single-provider paths).

## Assumptions

- Keycloak at `auth.boop.ninja`, realm `boop-ninja`, remains the primary OIDC issuer, and its client is configured to emit `groups` (group membership mapper) and `resource_access` client roles in tokens. Configuring the Keycloak realm itself is outside this feature.
- Google is integrated as an OIDC provider (it publishes discovery), reusing the 006-auth OIDC machinery rather than a new protocol stack.
- Account linking across providers, user provisioning, and authorization policy engines (Cedar, `Caller.can`) stay out of scope. This feature stops at identity, roles, groups and route guards, consistent with 006-auth.
- Role and group names are only known at runtime (they come from the identity provider), so they cannot be validated at compile time. FR-021's startup audit log is the mitigation.
- Memberships reflect the token or provider state at login or token refresh. Live membership revocation is handled by existing session invalidation (`authz_epoch`, session lifetimes), not by per-request provider calls.
- The default cap of 256 roles and 256 groups is enough for realistic realms. Operators can raise it.
- The existing 006-auth store, cookie, CSRF, session-policy and passkey behaviour is reused unchanged.
- Passkey approval is user presence plus verification on the user's own authenticator. It is not multi-party approval (one person approving another's action). Multi-party approval would be a later feature.
- WebAuthn's transaction-confirmation extensions are not reliably supported by browsers, so the action binding is enforced server-side by the approval token, not shown on the authenticator.
- The user directory from 006-auth is extended (additively) to store each user's membership snapshot, so passkey sign-ins (FR-030) can reuse it.
- Actix support is not planned. If it ever is, it will be its own spec adding a framework adapter over the same registry.
