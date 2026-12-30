# Authentication

Every mbround18 service signs users in the same way: an identity provider adapter, a session
store adapter, `__Host-` cookies with CSRF enforcement, and extractors that tell a handler who is
calling. This guide is for operators and for anyone wiring a new service. Crate APIs are in the
`llms.md` of each crate (start with
[`crates/mbr-auth-axum/llms.md`](../../crates/mbr-auth-axum/llms.md)); moving an existing
project is covered by [`auth-migration.md`](auth-migration.md). `apps/example-service` is the
reference wiring.

## Choose a provider

One `AuthState` holds one provider. Mount two states under different prefixes when a service
accepts several ways to sign in.

| Provider | Crate | Use when | Refresh | Roles come from |
|---|---|---|---|---|
| OpenID Connect (Keycloak, rauthy, Google, Entra) | `mbr-auth-oidc` | The organisation already has an IdP | ID token or UserInfo | `OIDC_ROLES_CLAIM` (`realm_access.roles` with the `keycloak` preset) |
| GitHub OAuth | `mbr-auth-oauth` (`github`) | Developer tools, org-gated access | none (tokens do not expire) | `GITHUB_ALLOWED_ORGS` + generic mapping |
| Discord OAuth | `mbr-auth-oauth` (`discord`) | Community services | yes | `DISCORD_REQUIRED_GUILD`, guild roles with `DISCORD_GUILD_ROLES=true` |
| Passkeys | `mbr-auth-passkeys` | Second factor, or primary login without an IdP | n/a | existing identity |
| Passkey approvals checked elsewhere | `mbr-auth-passkeys-verify` | Another program must verify what was approved without trusting the server ([guide](auth-providers.md#approvals-another-program-can-verify)) | n/a | n/a |
| Bearer access tokens | `mbr-auth-jwt` + `BearerLayer` | Resource servers (MCP, service-to-service) | n/a | `scope` claim |

Role mapping is shared by every provider. `*_ROLE_OWNER`, `*_ROLE_ADMIN` and `*_ROLE_USER` list
claim values; an empty `USER` list makes every member a user, a non-empty one restricts it;
`*_ROLE_REQUIRED` turns "no mapped role" into 403 `not_a_member`. The most privileged role is
first in `identity.roles` and in `/auth/me`.

A program on the person's own computer, such as a command-line tool, signs in to an
`mbr-auth-server` host with `mbr-auth-native`; see [native-sign-in.md](native-sign-in.md).

## Choose a store

| Store | Crate | Replicas | Needs |
|---|---|---|---|
| In memory | `mbr-auth-core` (`MemoryAuthStore`) | one | nothing; sessions die with the process |
| SQLite | `mbr-auth-store-sqlite` | one | a writable file (`DATABASE_URL=sqlite://data/auth.db`) |
| PostgreSQL | `mbr-auth-store-postgres` | any | `DATABASE_URL` (and `OWNER_DATABASE_URL` for migrations) |
| MongoDB | `mbr-auth-store-mongo` | any | `MONGODB_URI`; passkeys and recovery codes not yet |

All four pass the same conformance suite, so switching is a one-line change in the builder.
Only the token hash is stored; a database dump never contains a usable cookie. The SQL stores
embed their migrations and run them at `connect()`; use `connect_skip_migrations` when a job
owns the schema. The MongoDB store takes the service's existing `MongoStores`
(`MongoAuthStore::new(&stores)`), which creates its `auth_*` indexes idempotently. It implements
sessions, users and challenges only, so use it with `.store(..)`, not `.store_with_passkeys(..)`.

## Environment

| Variable | Default | Read by | Meaning |
|---|---|---|---|
| `PUBLIC_ORIGIN` | required with any provider | service | `https://` origin users see; cookie and CSRF rules derive from it |
| `OIDC_*` | see crate | `mbr-auth-oidc` | issuer, client, scopes, role mapping, manual endpoints |
| `GITHUB_*`, `DISCORD_*` | see crate | `mbr-auth-oauth` | client, scopes, org / guild gates |
| `PASSKEY_*` | see crate | `mbr-auth-passkeys` | RP id/name, challenge TTL, UV policy |
| `DATABASE_URL` | required for SQL stores | store crates | `postgres://` or `sqlite://` |
| `MONGODB_URI` | required for the MongoDB store | `mbr-store-mongo` | `mongodb://` or `mongodb+srv://` URI naming the database; TLS off loopback |
| `BEARER_ISSUER`, `BEARER_JWKS_URL`, `BEARER_RESOURCE` | unset | service | enables `BearerLayer`; resource defaults to `PUBLIC_ORIGIN` |
| `GITHUB_APP_*` | see crate | `mbr-github-app` | app credentials for installation tokens |

## Cookies and CSRF for SPAs

Two cookies are set on login, named from `AuthStateBuilder::cookie_name` (default `session`):

| Cookie | Flags | Holds |
|---|---|---|
| `__Host-session` | `HttpOnly; Secure; SameSite=Lax; Path=/` | opaque session token (the store keeps its SHA-256) |
| `__Host-session-csrf` | `Secure; SameSite=Strict; Path=/` (readable by JS) | CSRF token derived from the session |

A browser SPA does the following:

1. Send the user to `GET /auth/login?return_to=/app/path`. Only same-origin paths are honoured.
2. After the redirect back, call `GET /auth/me` for identity, roles and `csrfToken`.
3. Put the token in `x-csrf-token` on every `POST`/`PUT`/`PATCH`/`DELETE`. `CsrfLayer` also
   accepts a matching `Origin` or `Sec-Fetch-Site: same-origin`, so plain form posts work.
4. On a 401 with `loginUrl`, redirect there. The cookie was already cleared by that response.
5. Log out with `POST /auth/logout` (CSRF applies); the service redirects to
   `post_logout_redirect` or to the IdP's end-session URL.

Sessions expire 8 h after login or 30 min after the last request, whichever comes first
(`SessionPolicy`). `/auth/me` reports both deadlines.

## Passkeys and recovery

Enable with the `passkeys` feature of `mbr-auth-axum` and `store_with_passkeys(..)` on a store
that implements the passkey ports (all three do). A signed-in user registers through
`POST /auth/passkeys/register/start` → `navigator.credentials.create` →
`/auth/passkeys/register/finish`. The response to the first registration carries ten recovery
codes; show them once and never again, they are stored hashed.

Signing in with a passkey (`/auth/passkeys/login/start` with `{"conditional": true}` for
browser autofill, then `/login/finish`) issues the same session as an IdP login. Rules that are
not configurable:

- User verification is required. A key without PIN or biometric cannot sign in.
- A sign counter that goes backwards marks the credential `credential_cloned` and refuses it.
- The last credential cannot be deleted while no other login method exists
  (`last_credential`); unused recovery codes do not count.
- `POST /auth/recovery` with a code signs in with the `credential_management` scope only: enough
  to register a new passkey, not enough for `SessionUser`-protected routes.

### Inviting people

A service with passkeys and no other login needs a way to let people in. Give the builder the
same store for invitations:

```rust
let auth = AuthState::builder(origin)
    .store_with_passkeys(store.clone())
    .invitations(store)
    .passkeys(passkeys)
    .finish()?;

// In a route only administrators can reach:
let invited = auth
    .invitations
    .as_ref()
    .expect("configured above")
    .issue(identity, Duration::from_hours(48))
    .await?;
let link = format!("{origin}join#{}", invited.token.expose_secret());
```

The page behind the link reads the token from `location.hash`, clears it with
`history.replaceState` and shows a "Join" button. The button calls `redeemInvitation(token)` from
`@mbround18/auth-client/passkeys`. Show the account name it returns, then call
`registerPasskey()` when the person confirms. They then sign in with that passkey.

- **Never redeem on page load.** Redeeming replaces the current session, so anyone could send a
  link that quietly moves the reader into the sender's account. If the reader is already signed
  in, say so before they press the button.
- **Keep the token after the `#`.** That part of an address isn't sent to servers, so it stays out
  of access logs.
- **Check who is inviting.** The library doesn't: an invitation can carry any role.
- A link works once and for at most 30 days. A new one for the same person replaces it, and
  `withdraw(&user)` takes it back. Every link that doesn't work gets the same 410
  `invitation_gone`.
- Inviting someone who is already a user lets them back in to register another passkey. Their
  roles stay as they are now, whatever the invitation says.
- For the first administrator, add a one-off command that issues an invitation and prints the
  link to the operator's terminal. Don't print it when the service starts: anyone who can read
  the logs could use it first. Run the command again if the link is lost or no passkey was made.

The MongoDB store has neither passkeys nor invitations.

### Rate limits

The anonymous sign-in routes, `/invitations/redeem` included, are exempt from `CsrfLayer` and must be rate-limited by the
service (`SIGN_IN_RATE` in the example).

## Bearer resource servers

An API that receives OAuth access tokens (an MCP server, a service called by another service)
wraps its routes in `BearerLayer` over an `AccessTokenVerifier`. The verifier checks `iss`, that
`aud` contains the resource, `exp`/`nbf`/`iat` with at most 5 min of leeway, that `alg` is RS256
or ES256, and any required scopes. Failures answer per RFC 6750 with a `WWW-Authenticate`
challenge pointing at `resource_metadata`, so clients can discover the issuer. JWKS keys are
cached: an unknown `kid` triggers one fetch, keys refresh after 15 min, and unreachable issuers
degrade to 502 `upstream_unavailable` only when nothing is cached. Register `JwksHealth` as a
soft health check.

## Operator runbook: ending sessions

Both procedures work on any store and take effect on the user's next request.

| Situation | Action | Effect |
|---|---|---|
| Lost device, suspected compromise | `auth.sessions.end_all(&user, EndReason::Revoked)` | sessions deleted now; `Ended` events published |
| Someone leaves | `auth.remove_user(&user)` | user, passkeys, recovery codes, open invitation and every session deleted; `auth.users.remove` alone leaves them signed in |
| Roles or groups changed | `auth.bump_authz_epoch(&user)` | every session issued before the bump ends on its next use; user logs in again |
| Service-wide incident | bump every row in `auth_user_epochs` (SQL in the `mbr-auth-axum` README) | all users re-authenticate |
| Rotated webhook secret | `WebhookVerifyLayer::rotate(Secrets::new(new).with_previous(old, until))` | both accepted until `until` |

`UserId` is `issuer#subject`; find it in `/auth/me` (`userId`) or the `auth_users` table.
Subscribe to `auth.subscribe()` to forward `SessionEvent`s to audit logs or NATS.

## An issuer at an internal address

When browsers reach the issuer at a public address but your server reaches it at another one,
such as Keycloak inside the same cluster, set the endpoints and list the internal origin:

```sh
OIDC_ISSUER=https://id.example.com/realms/main
OIDC_AUTHORIZATION_URL=https://id.example.com/realms/main/protocol/openid-connect/auth
OIDC_END_SESSION_URL=https://id.example.com/realms/main/protocol/openid-connect/logout
OIDC_TOKEN_URL=http://keycloak:8080/realms/main/protocol/openid-connect/token
OIDC_JWKS_URL=http://keycloak:8080/realms/main/protocol/openid-connect/certs
OIDC_USERINFO_URL=http://keycloak:8080/realms/main/protocol/openid-connect/userinfo
OIDC_ALLOWED_ORIGINS=http://keycloak:8080
```

Tokens must still name the public issuer. Each entry is one exact origin; wildcards are refused.
The pages the browser visits (authorization and logout) stay `https`.

## Security defaults

- Session tokens are 256-bit random, stored only as SHA-256; cookies are `__Host-`, `Secure`,
  `HttpOnly`.
- `PUBLIC_ORIGIN` must be `https://` outside loopback; the builder refuses otherwise.
- Login uses PKCE S256, `state` and `nonce`; the callback rejects a mismatch of any of them.
- ID and access tokens accept RS256 and ES256 only; `alg=none`, HS* and unknown `kid` fail.
- Provider HTTP clients are origin-locked to the issuer (and `OIDC_ALLOWED_ORIGINS`), capped at
  1 MiB and 10 s.
- CSRF is enforced on every mutation under `CsrfLayer`; the anonymous passkey sign-in routes
  are the only exemption.
- A passkey used while the page sits in another site's frame is refused, for registration,
  sign-in and approvals.
- Secrets (client secrets, private keys, tokens) are `SecretString`/`SecretBox` and never
  appear in `Debug` output, logs or error bodies.
- Webhook signatures are compared in constant time; bodies and signatures are never logged.
- Files holding keys (`*_FILE`) must be `0600` or stricter (`mbr-k8s-auth`).

### Every opt-out and its consequence

| Opt-out | Where | Consequence |
|---|---|---|
| `PASSKEY_DANGER_UV_PREFERRED=true` / `danger_user_verification_preferred(true)` | `mbr-auth-passkeys` | A passkey on an unlocked security key signs in without PIN or biometric. Possession becomes the only factor. Only for kiosks that cannot verify users. |
| `OIDC_ORIGIN_LOCKED=false` | `mbr-auth-oidc` | Discovery documents may point the client at another host, which then receives the client secret and code. Tests only. |
| `OIDC_ALLOWED_ORIGINS` with an `http://` entry | `mbr-auth-oidc` | The client secret, code and tokens cross that network without TLS. Only for a private network you trust. |
| `CsrfConfig::require_token(false)` (default) | `mbr-auth-core` | Mutations are accepted on `Origin` / `Sec-Fetch-Site` alone; `require_token(true)` demands the header on every mutation. |
| `OptionalUser` | `mbr-auth-axum` | The route is public; it only learns who is calling when a cookie is present. |
| `connect_skip_migrations` | store crates | The schema is someone else's responsibility; a missing migration surfaces as a query error at runtime. |
| `OIDC_CLIENT_SECRET` unset | `mbr-auth-oidc` | Public client; PKCE is the only proof of the client. Register it as public at the IdP. |

There is no switch for `SameSite`, cookie `Secure`, the algorithm allow-list, the token hash,
the leeway cap or the sign-counter check.
