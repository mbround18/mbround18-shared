# Declaring auth providers, guarding routes and passkey approval

This guide covers the declarative layer on top of [`auth.md`](auth.md):

- one `#[auth_providers]` line wires every identity provider;
- `#[require_role]` and its siblings guard Axum handlers on roles and groups;
- `#[require_approval]` asks for a fresh passkey assertion before a sensitive handler runs.

Axum and Tower are the only supported framework.

## Dependencies

```toml
[dependencies]
mbr-auth-providers = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.6", features = ["github", "passkeys"] }
mbr-auth-axum = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.6", features = ["providers", "macros", "passkeys"] }
```

| Crate | Feature | Turns on |
|---|---|---|
| `mbr-auth-providers` | `oidc` (default) | the `oidc(..)` and `google` entries |
| | `github`, `discord` | those OAuth entries |
| | `passkeys` | the `passkeys` entry |
| `mbr-auth-axum` | `providers` | `AuthStateBuilder::providers(..)` |
| | `macros` | `require_role`, `require_group`, `require_any`, `require_all` |
| | `macros` + `passkeys` | `require_approval` |
| | `otel` | the counters listed under [Observability](#observability) |

## Wiring

```rust,ignore
use mbr_auth_axum::{AuthState, require_approval, require_group, require_role, routes};
use mbr_auth_providers::auth_providers;

#[auth_providers(oidc(name = "keycloak"), github, passkeys)]
pub struct Auth;

#[require_role("admin")]
async fn admin() -> &'static str { "ok" }

#[require_group("/ops")]
#[require_approval]
async fn deploy(axum::Json(req): axum::Json<serde_json::Value>) -> String { req.to_string() }

let origin: url::Url = "https://app.example".parse()?;
let loaded = Auth::from_env(&origin).await?;
let auth = AuthState::builder(origin).providers(loaded).in_memory().finish()?;
let app = axum::Router::new()
    .route("/admin", axum::routing::get(admin))
    .route("/deploy", axum::routing::post(deploy))
    .layer(auth.csrf_layer())
    .nest("/auth", routes(auth.clone()))
    .with_state(auth);
```

Swap `.in_memory()` for `.store(PgAuthStore::..)` (or SQLite) in production; see [`auth.md`](auth.md).

## Declaring providers

```text
#[auth_providers( entry, ... )]   on a unit struct
entry := oidc | github | discord | google | passkeys,
         optionally with (name = "<id>", display = "<text>", preset = keycloak | generic)
```

- `name` is the provider id. It defaults to the kind (`oidc` for `oidc`) and must match `[a-z][a-z0-9-]{0,31}`.
- `display` is the label in `GET /auth/providers`.
- `preset` applies to `oidc` only and defaults to `keycloak`.

Mistakes fail at compile time, with the error on the offending token:

- an unknown kind;
- a duplicate id;
- a bad id;
- `preset` on a non-OIDC entry;
- an empty list;
- a non-unit struct;
- a kind whose `mbr-auth-providers` feature is off.

The macro generates:

- `Auth::specs()`;
- `Auth::from_env(&origin)`;
- `Auth::from_lookup(&lookup, &origin)`, which takes any `mbr_config::Lookup`, such as a `HashMap` in tests.

None of this generated code refers to Axum.

## Environment

`<P>` is the id uppercased, with `-` replaced by `_`. Every secret also accepts `<VAR>_FILE`. The loader checks every enabled provider first, then returns one error listing every problem. It never prints a value:

```text
auth provider configuration is invalid (2 problems):
  KEYCLOAK_CLIENT_ID: missing
  GITHUB_CLIENT_SECRET: missing (or GITHUB_CLIENT_SECRET_FILE)
```

### All providers

| Variable | Default | Notes |
|---|---|---|
| `<P>_ENABLED` | `true` | `false` skips the provider and its checks |
| `<P>_REDIRECT_URL` | `<origin>/auth/<id>/callback`, or `<origin>/auth/callback` with exactly one provider | |

### `oidc` and `google`

| Variable | Required | Notes |
|---|---|---|
| `<P>_ISSUER` (or `_ISSUER_URL`) | yes; `google` is fixed to `https://accounts.google.com` | Discovery runs at load time |
| `<P>_CLIENT_ID` | yes | |
| `<P>_CLIENT_SECRET` | `google` only | Keycloak and generic clients may be public clients using PKCE |
| `<P>_SCOPES` | no | |
| `<P>_CLAIMS_PRESET` | no | `keycloak`, `generic`, `keycloak-client` or `google`; overrides the declared preset |
| `<P>_ALLOWED_DOMAINS` | no | `google`: allow-list for the `hd` claim |
| `<P>_MEMBERSHIP_CLIENTS` | no | Keycloak client-role filter; empty keeps every client |

The other `mbr-auth-oidc` variables, such as `_CA_FILE`, `_ROLES_CLAIM` and `_SILENT_REAUTH`, work as before.

### `github`

`<P>_CLIENT_ID` and `<P>_CLIENT_SECRET` are required. The optional variables are:

- `<P>_ALLOWED_ORGS`;
- `<P>_MAP_ORGS` (a boolean);
- `<P>_MEMBERSHIP_ORGS`.

### `discord`

`<P>_CLIENT_ID` and `<P>_CLIENT_SECRET` are required. The optional variables are:

- `<P>_REQUIRED_GUILD`;
- `<P>_MAP_GUILDS` (guild ids, comma-separated).

### `passkeys`

A `passkeys` entry turns on the passkey routes with `PasskeyConfig` defaults derived from the public origin: the RP id is the origin's host. To use `PASSKEY_RP_ID`, `PASSKEY_RP_NAME` and the other `PASSKEY_*` variables, pass them in explicitly: `.passkeys(PasskeyConfig::from_env(&lookup, &origin)?)`. An explicit config wins over the defaults.

## Roles and groups

Every login normalises the provider's claims into `Memberships`:

- **Roles** are `ScopedRole`s held either at provider scope (Keycloak realm roles) or on a resource (Keycloak client roles, Discord guild roles).
- **Groups** are `GroupPath`s such as `/ops/oncall`.

Each list is capped at 256 entries.

| Source | Roles | Groups |
|---|---|---|
| Keycloak preset | `realm_access.roles`, plus `resource_access.<client>.roles` scoped to the client | `groups` |
| Generic preset | top-level `roles` | top-level `groups` |
| GitHub with `map_memberships(true)` / `<P>_MAP_ORGS` | none | `/<org>` and `/<org>/<team>`, optionally filtered by `<P>_MEMBERSHIP_ORGS`; adds the `read:org` scope |
| Discord with `map_guilds([..])` / `<P>_MAP_GUILDS` | guild role ids, scoped to the guild | `/<guild-id>`; adds the `guilds` and `guilds.members.read` scopes |

GitHub and Discord mapping is off by default. When it is off, the provider requests no extra scopes and makes no extra API calls.

For Keycloak groups:

1. Add a *Group Membership* mapper to the client.
2. Set the token claim name to `groups`.
3. Turn on *Full group path*.

Bearer tokens get memberships from `AuthStateBuilder::bearer_memberships(MembershipMapping::keycloak())`. Roles that a service assigns itself (`UserDirectory::assigned`) are merged into session memberships on every request.

## Guarding routes

```rust,ignore
#[require_role("admin")]                          // provider/realm role
#[require_role(client = "keel", role = "deploy")] // client role
#[require_group("/ops")]                          // /ops or any subgroup
#[require_group("/ops", exact)]
#[require_any(role("admin"), group("/ops"))]
#[require_all(role("admin"), any(group("/ops"), group("/sre")))]
```

- Several attributes on one handler must all pass.
- Each macro adds a `Guard<_>` extractor as the first parameter and leaves the body unchanged.
- The `AuthedUser` extractor gives a handler the caller and their effective memberships without requiring anything.

The Tower form fits routes you do not own, or router-wide checks:

```rust,ignore
.route_layer(RequireLayer::new(auth.clone(), Requirement::role("admin")).named("/admin"))
```

The caller is resolved from the first of these that applies:

1. the session cookie;
2. bearer claims from `BearerLayer`;
3. an API key, which carries no memberships.

| Condition | Status | `code` |
|---|---|---|
| Nobody signed in | 401 | `unauthenticated` (with `loginUrl`) |
| Role requirement failed | 403 | `insufficient_role` |
| Group requirement failed | 403 | `insufficient_group` |

Denials never name the missing role or group. The handler and its body extractors do not run.

## Passkey approval

`#[require_approval]` makes a handler wait for a fresh, user-verified passkey assertion. The assertion is bound to:

- the user;
- the session;
- the exact request: method, matched path, raw path, query and a SHA-256 hash of the body.

```rust,ignore
#[require_approval]                                    // one approval per request; challenge ttl 120s; body limit 1 MiB
#[require_approval(window = "10m")]                    // one approval covers this route for up to 15m
#[require_approval(ttl = "5m", body_limit = "4MiB")]   // ttl up to 10m
#[require_approval(unbound_body)]                      // digest leaves out the body (logged at startup)
#[require_approval(exempt_bearer(role("automation")))] // bearer callers holding the role skip approval
```

The Tower form is `ApprovalLayer::new(auth.clone(), ApprovalSpec::per_request())?.requiring(..).named("/deploy")`.

### Order of checks

1. Authentication (401).
2. Role and group guards (403 `insufficient_*`). A caller who fails them never gets a challenge.
3. Body size (413 `payload_too_large`).
4. Approval.

### Flow

1. The first request gets a 403 with `code: "approval_required"`. Its `approval` object carries `challengeId`, `mode`, `expiresAt` and the WebAuthn `publicKey` request options.
2. The client asks the authenticator to sign.
3. The client resends the identical request with the header `x-auth-approval: base64url({"challengeId": .., "credential": ..})`.
4. The server consumes the challenge atomically, so a replay gets `approval_invalid`, and checks the digest. Then the handler runs.

`@mbround18/auth-client`'s `withApproval(send)` does steps 2–3 for you. It resolves `{cancelled: true}` if the user dismisses the prompt.

| Status | `code` | When |
|---|---|---|
| 403 | `approval_required` | No approval yet, or the window has expired; the response carries a new challenge |
| 403 | `approval_invalid` | Malformed header; an unknown, used or expired challenge; a mismatch; or a bad assertion. No new challenge is issued |
| 403 | `passkey_required` | The user has no passkey; the body includes `registerUrl` |
| 403 | `approval_not_available` | A bearer or API-key caller on a route without an exemption |
| 413 | `payload_too_large` | The body is over `body_limit` |

Error bodies use the repository's `{"error", "code"}` shape, with the extra fields alongside.

### Stacking

- Put role and group checks inside the approval, as attributes on the same handler or with `ApprovalLayer::requiring(..)`, so that they run first.
- A `RequireLayer` outside an `ApprovalLayer` works. However, the startup audit then shows the outer guard twice, and one of those entries carries `approval=none`.

## Approvals another program can verify

`#[require_approval]` signs a random challenge, so only the server knows what was approved. When a second program must be able to check an approval without trusting the server, have the passkey sign the record itself:

```rust,ignore
// On the server
let record = ApprovalRecord::new("myapp.approval", id, expires_at_unix, body)?;
let start = ceremonies.signed_approval_start(&user, &record, ttl).await?;
// The browser signs `start.public_key`, then:
let done = ceremonies.signed_approval_finish(&start.challenge_id, &credential, &user).await?;
// Send `done.record.to_bytes()` and `done.assertion` to the other program.

// In the other program
let verifier = ApprovalVerifier::new("myapp.approval", "app.example", &origin)?;
let approved = verifier.verify(&record_bytes, &assertion, &public_key)?;
```

The other program depends only on `mbr-auth-passkeys-verify`. The record has one byte form: JSON with sorted ASCII keys, no whitespace, and only integers from -(2^53-1) to 2^53-1. Send those bytes unchanged. Any [RFC 8785](https://www.rfc-editor.org/rfc/rfc8785) encoder produces the same ones.

The verifier checks the signature, the record, the context, the RP id and the exact origin. It always requires user verification, even with `PASSKEY_DANGER_UV_PREFERRED`, and refuses assertions made in another site's frame.

The other program still has to:

- get the public key (`PasskeyCredential::public_key`) from a source it trusts, at enrolment, and drop it when the passkey is removed;
- accept each record id once, and only ids it issued;
- check `record.is_expired(now)`;
- compare every field of the body with what it is about to do.

The passkey prompt doesn't show the record. The page has to show it, and a page that lies about it can still get another record signed.

## Startup audit

`routes(auth)` logs one `info!` line per macro-declared requirement, on target `mbr_auth::audit`:

```text
handler=my_service::api::deploy requirement=group(/ops) approval=request
```

`RequireLayer::named` and `ApprovalLayer::named` log their own lines, with `route=<label>`. Bearer exemptions and `unbound_body` are listed too.

**Deviation from FR-021:** macro-declared rules are logged by **handler path**, not route pattern. An attribute macro cannot see the pattern, because the pattern is bound later in `Router::route`. To get the pattern in the log, use the layer form with `.named("/pattern")`.

Approval decisions are audited on the same target as `approval.issued`, `approval.granted`, `approval.rejected` (with a `reason`) and `approval.window_used`. Each event carries the user id, the route label, the mode and the challenge id. Request bodies and credential contents are never logged.

## Observability

Spans:

- `auth.callback`;
- `auth.passkeys.*`;
- `auth.approval.*`.

With `mbr-auth-axum/otel`, these counters come from the global meter `mbr_auth`:

| Counter | Labels |
|---|---|
| `mbr_auth.logins` | `provider`, `outcome` (`success` / `failure`) |
| `mbr_auth.guard.denials` | `rule` (`role` / `group`) |
| `mbr_auth.approvals` | `outcome` (`issued` / `granted` / `window_used` / `rejected`), `mode` (`request` / `window`) |

Subjects, emails, roles and groups are never labels. Register the meter provider (for example with `mbr-telemetry`) before serving requests: the counters bind to the global meter the first time they are used.
