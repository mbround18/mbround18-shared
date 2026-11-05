# Contract: HTTP routes mounted by `mbr-auth-axum::routes(state)`

Prefix default `/auth` (`RoutePaths::prefix`). All JSON errors are 003 `ApiError` bodies: `{"error": "<message>", "code": "<code>", "requestId": "<id>"}` (Simple) or problem+json (Problem). Cookie names: `S` = `__Host-<name>` session cookie, `C` = `__Host-<name>-csrf` (on loopback `http` origins the `__Host-` prefix and `Secure` are dropped). `Set-Cookie S` means `S=<token>; Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age=<policy.absolute>`; `Set-Cookie C` means `C=<csrf>; Path=/; Secure; SameSite=Strict; Max-Age=<policy.absolute>`; "clear" means the same cookie with empty value and `Max-Age=0`.

Every response from these routes carries `Cache-Control: no-store`. Every route runs inside a `tracing` span named after the route (`auth.login`, `auth.callback`, `auth.logout`, `auth.me`, `auth.passkeys.*`, `auth.recovery`) with `auth.provider` and, once known, `enduser.id`.

## Browser login (feature `oidc` | `oauth-github` | `oauth-discord`)

### `GET /auth/login?return_to=<path>`
- Query: `return_to` optional; sanitised with `safe_return_path` (default `/`). `silent=1` optional when `silent_reauth` is configured.
- Effect: `PendingLogin::new`, stored as `Challenge{kind: OidcLogin, id: state}` (TTL 10 min).
- 303 `Location: <provider.authorization_url(pending)>`. No cookies set.
- 503 `provider_unavailable` when `AuthState.provider` is `None` (passkey-only deployment).

### `GET /auth/callback?code=<code>&state=<state>` (also `?error=<e>&error_description=<d>&state=<state>`)
- `error` present: challenge taken (consumed), 400 `{"code":"login_denied","error":"<error>"}`; `error_description` logged, not echoed.
- Unknown/expired/consumed `state`: 400 `invalid_state`.
- `exchange` errors per contracts/identity-provider.md (401 `invalid_token`, 403 `not_a_member`, 502 `upstream_unavailable`).
- Success: `users.upsert`, `sessions.issue(.., Full)`; 303 `Location: <pending.return_to>`; `Set-Cookie S`, `Set-Cookie C`.

### `POST /auth/logout`
- Requires: cookie `S` resolving to a session (any scope) → else 401 `unauthenticated` (cookies cleared anyway); `check_mutation` → else 403 `csrf_rejected`.
- Effect: `sessions.end(hash, Logout)`; clear `S` and `C`.
- 303 `Location: <provider.end_session(verified, post_logout_redirect)>` when `Some`, else `Location: <routes.post_logout_redirect>` (default `/`).
- Request body is ignored; `Content-Type` is not required (HTML forms and `fetch` both work).

### `GET /auth/me`
- Requires cookie `S` → else 401 `{"error":"unauthenticated","code":"unauthenticated","loginUrl":"/auth/login"}`.
- 200:
```json
{
  "identity": { "subject": "…", "issuer": "…", "email": "…", "displayName": "…", "roles": ["admin"], "claims": { } },
  "userId": "https://auth.boop.ninja/realms/boop-ninja#1234",
  "provider": "oidc",
  "scope": "full",
  "csrfToken": "<hex>",
  "createdAt": "2026-11-05T12:00:00Z",
  "expiresAt": "2026-11-05T20:00:00Z",
  "idleExpiresAt": "2026-11-05T12:30:00Z"
}
```
- `claims` is included only when `RoutePaths::expose_claims` is true (default false; raw claims may contain PII).

## Passkeys (feature `passkeys`)

### `POST /auth/passkeys/register/start`
- Requires `S` (scope Full or CredentialManagement) → 401; `check_mutation` → 403 `csrf_rejected`; `Content-Type: application/json`.
- Body: `{"nickname": "YubiKey 5C"}` (nickname 0–64 chars; default `""`).
- 200: `{"challengeId": "<base64url>", "publicKey": <CreationChallengeResponse.publicKey>}`. Challenge TTL 5 min, bound to the session's `user_id`.

### `POST /auth/passkeys/register/finish`
- Requires as above. Body: `{"challengeId": "…", "nickname": "…", "credential": <RegisterPublicKeyCredential>}`.
- 400 `invalid_state` (unknown/expired/consumed/other user's challenge); 400 `invalid_credential` (attestation/clientData failure, rp_id/origin mismatch, excluded credential); 403 `user_verification_required`.
- 201: `{"credential": <PasskeySummary>, "recoveryCodes": ["XXXXXXXX-XXXXXXXX", … 10] | null}`; `recoveryCodes` is non-null only for the user's first credential.

`PasskeySummary`: `{"credentialId": "<base64url>", "nickname": "…", "createdAt": "…", "lastUsedAt": "…|null", "transports": ["internal","hybrid"], "backupEligible": true, "backupState": true, "counterSupported": false, "cloned": false, "aaguid": "<uuid>|null"}`.

### `POST /auth/passkeys/login/start`
- Anonymous. Body `{}` (or empty). `Content-Type: application/json` required when a body is present.
- 200: `{"challengeId": "…", "publicKey": <RequestChallengeResponse.publicKey>}` (discoverable credential request, `userVerification: "required"`, no `allowCredentials`).
- Intended to sit behind 005 `RateLimitLayer`.

### `POST /auth/passkeys/login/finish`
- Anonymous. Body: `{"challengeId": "…", "credential": <PublicKeyCredential>}`.
- 400 `invalid_state`; 401 `invalid_credential` (unknown id, flagged clone, signature/origin failure); 403 `user_verification_required`; 403 `credential_cloned` (counter did not increase; credential flagged); 403 `unknown_user` (directory has no identity for the credential's user).
- 200: same body as `GET /auth/me` with `"provider": "passkey"`; `Set-Cookie S`, `Set-Cookie C`.

### `GET /auth/passkeys`
- Requires `S` (any scope). 200 `{"passkeys": [<PasskeySummary>, …], "recoveryCodesRemaining": 7}`.

### `PATCH /auth/passkeys/{credentialId}`
- Requires `S` (any scope) + CSRF. Body `{"nickname": "…"}`. 200 `<PasskeySummary>`; 404 `not_found` when not the caller's credential.

### `DELETE /auth/passkeys/{credentialId}`
- Requires `S` (any scope) + CSRF. 204; 404 `not_found`; 409 `last_credential` when it is the user's last passkey, the user has no unused recovery codes and no OIDC provider is configured.

### `POST /auth/recovery`
- Anonymous. Body `{"code": "XXXXXXXX-XXXXXXXX"}`. Intended to sit behind `RateLimitLayer`.
- 401 `invalid_recovery_code` (also for malformed input, after a constant-time-equivalent dummy hash so timing does not distinguish "malformed" from "unknown"); 403 `unknown_user`.
- 200: `/auth/me` body with `"provider": "recovery", "scope": "credential_management"`; `Set-Cookie S` and `C` with `Max-Age=900`.

### `POST /auth/recovery/regenerate`
- Requires `S` (any scope) + CSRF. 200 `{"recoveryCodes": [… 10]}`; the previous set is invalidated.

## Extractors and layers (non-route behaviour)

| Item | Behaviour |
|---|---|
| `SessionUser` | Session with scope `Full`; 401 `unauthenticated` with `loginUrl`; 403 `insufficient_scope` for `CredentialManagement` |
| `ManagementUser` | Any scope; 401 otherwise |
| `OptionalUser` | Never fails; `None` when absent/invalid |
| `Credential` | `Authorization: Bearer` → `ApiKeyResolver`; else cookie; 401 `unauthenticated`; 502 `upstream_unavailable` when the resolver fails with `Upstream` |
| `CsrfLayer` | GET/HEAD/OPTIONS pass through; otherwise requires `ManagementUser` (401) and `check_mutation` (403 `csrf_rejected`); inserts `SessionUser` extension |
| `PrincipalLayer` | Inserts `CurrentPrincipal` on every request; never rejects |

Status/code table for all codes: `unauthenticated` 401, `invalid_token` 401, `invalid_credential` 401, `invalid_recovery_code` 401, `forbidden` 403, `insufficient_scope` 403, `not_a_member` 403, `csrf_rejected` 403, `credential_cloned` 403, `user_verification_required` 403, `unknown_user` 403, `invalid_state` 400, `login_denied` 400, `not_found` 404, `last_credential` 409, `upstream_unavailable` 502, `provider_unavailable` 503, `internal` 500.
