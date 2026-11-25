# Contract: HTTP routes and per-route passkey approval

## Provider routes (prefix default `/auth`)

| Method | Path | Notes |
|---|---|---|
| GET | `/auth/providers` | `[{"id":"keycloak","name":"Keycloak","kind":"oidc","loginUrl":"/auth/keycloak/login"}, {"id":"passkeys","name":"Passkey","kind":"passkeys","loginUrl":"/auth/passkeys/login/start"}]`. Only enabled providers are listed. |
| GET | `/auth/<id>/login` | Starts that provider's login. |
| GET | `/auth/<id>/callback` | Rejects a `state` issued for another id: 400 `invalid_state`. |
| GET | `/auth/login`, `/auth/callback` | Only when exactly one non-passkey provider is registered (006 compatibility). Otherwise `/auth/login` returns 400 `provider_required`. |

The session `provider` field is the registry id.

## Approval

### Declaring

```rust
#[require_approval]                               // per request, ttl 120s, body limit 1 MiB
#[require_approval(window = "10m")]               // ≤ 15m
#[require_approval(ttl = "5m", body_limit = "4MiB")]
#[require_approval(unbound_body)]                 // digest omits body (logged at startup)
#[require_approval(exempt_bearer(role("automation")))]
```

The tower equivalent is `route_layer(ApprovalLayer::new(ApprovalSpec::per_request()).named("/deploy"))`. The layer applies the same check.

### Action digest

```text
digest = hex(SHA-256( METHOD "\n" MATCHED_PATH "\n" RAW_PATH "\n" QUERY "\n" hex(SHA-256(body)) ))
```

For GET, HEAD and `unbound_body`, the body hash is the empty string.

### Ordering (FR-033)

1. Authentication. Failure gives 401.
2. Role/group guards. Failure gives 403 `insufficient_*`; no challenge is issued.
3. Body larger than the limit: 413 `payload_too_large`.
4. Approval.

### First request (no `x-auth-approval`, no active window)

`403`:

```json
{
  "code": "approval_required",
  "message": "This action needs passkey approval.",
  "approval": {
    "challengeId": "…",
    "mode": "request",
    "expiresAt": "2026-11-24T12:02:00Z",
    "publicKey": { "challenge": "…", "rpId": "…", "allowCredentials": [ … ], "userVerification": "required", "timeout": 120000 }
  }
}
```

### Retry

The client sends the same method, path, query and body, plus the header:

```text
x-auth-approval: base64url(JSON {"challengeId": "...", "credential": <PublicKeyCredential JSON>})
```

The server consumes the challenge atomically and checks the user, the session and the recomputed digest. It then verifies the assertion: UV required, the credential belongs to the user, and the sign count does not regress. On success the handler runs.

### Error codes

| Status | Code | When |
|---|---|---|
| 403 | `approval_required` | No or expired window. The response carries a new challenge. |
| 403 | `approval_invalid` | Malformed header, an unknown, used or expired challenge, a digest, user or session mismatch, or assertion failure. No new challenge is issued; the client restarts from a plain request. |
| 403 | `passkey_required` | The user has no registered passkey. The body includes `registerUrl`. |
| 403 | `approval_not_available` | Bearer or API key principal on a non-exempt route. |
| 413 | `payload_too_large` | Body over the limit. |

### Audit events (target `mbr_auth::audit`)

The events are `approval.issued`, `approval.granted`, `approval.rejected{reason}` and `approval.window_used`. Each carries the user id, handler or route label, mode and challenge id. Bodies and credential contents are never logged.

## TS client

```ts
import { withApproval } from "@mbround18/auth-client";
const res = await withApproval((headers) => fetch("/api/deploy", { method: "POST", body, headers }));
if ("cancelled" in res) { /* user dismissed the prompt */ }
```
