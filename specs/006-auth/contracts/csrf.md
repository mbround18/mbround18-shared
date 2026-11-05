# Contract: CSRF and cookies

## Cookies (`mbr-auth-axum::CookieConfig`)

| Cookie | Name | Attributes | Readable by JS | Purpose |
|---|---|---|---|---|
| Session | `__Host-<name>` (default `__Host-session`) | `Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age=<absolute>` | no | opaque session token (base64url, 43 chars) |
| CSRF | `__Host-<name>-csrf` | `Path=/; Secure; SameSite=Strict; Max-Age=<absolute>` | yes | derived CSRF token for double-submit; also returned by `/auth/me` |

Rules:
- `__Host-` prefix and `Secure` are present whenever `PUBLIC_ORIGIN` is `https` or its host is not loopback. For `http://localhost:*` / `http://127.0.0.1:*` both are dropped (browsers refuse `__Host-` without `Secure`). Any other `http://` origin is a startup `AuthError::Config`.
- `__Host-` cookies never carry `Domain` and always `Path=/`; `CookieConfig` has no `domain` setter.
- `SameSite` of the session cookie defaults to `Lax` (research R1, flagged) and can be set to `Strict`. The CSRF cookie is always `Strict`.
- `cookie_value(headers, name)` iterates every `Cookie` header, splits on `;`, trims, and returns the first `name=value` match. No percent-decoding (token alphabet is base64url).
- `clear_*` emit the same name and attributes with an empty value and `Max-Age=0`.
- Cookie values and `Set-Cookie` headers are never logged; `HeaderValue::set_sensitive(true)` is applied.

## `check_mutation(parts, session_csrf, cfg)` decision table

Applied by `CsrfLayer` and by every mutating ready-made route (`POST /auth/logout`, passkey register/manage, recovery regenerate). Safe methods (`GET`, `HEAD`, `OPTIONS`) are never checked.

| `Origin` | `Sec-Fetch-Site` | `x-csrf-token` | Result |
|---|---|---|---|
| == public origin | absent / `same-origin` / `none` | absent (and `require_token = false`) | OK |
| == public origin | absent / `same-origin` | present, `ct_eq` match | OK |
| == public origin | absent / `same-origin` | present, mismatch | `TokenMismatch` → 403 `csrf_rejected` |
| == public origin | `cross-site` / `same-site` | any | `CrossSite` → 403 |
| != public origin (incl. `null`) | any | any | `OriginMismatch` → 403 |
| absent | `cross-site` | any | `CrossSite` → 403 |
| absent | absent / `same-origin` / `none` | present, match | OK (non-browser client) |
| absent | absent / `same-origin` / `none` | absent or mismatch | `MissingToken` / `TokenMismatch` → 403 |
| any | any | `require_token = true` and token absent | `MissingToken` → 403 |

Origin comparison is scheme + host + port, case-insensitive host, default ports normalised. `public_origin` is `PUBLIC_ORIGIN` from 002 (`CsrfConfig::from_public_origin`).

Interaction with 005 `Hardening`'s `SameOriginForMutations`: when both are installed, the 005 gate runs first (outer) and rejects obvious cross-site mutations without a store lookup; `CsrfLayer` then adds the session requirement and the token check. Neither depends on the other.

## `safe_return_path(input) -> String`

Returns `input` only if all hold, else `"/"`:
- starts with `/` and not `//`;
- contains no `\`, no control characters, no `\r` `\n`;
- has no scheme (`^[a-zA-Z][a-zA-Z0-9+.-]*:` does not match the start);
- length ≤ 2048;
- after percent-decoding does not start with `//` or `/\`.
Query and fragment are preserved. Tests pin: `/dash`, `/a?b=c#d` pass; `//evil`, `/\evil`, `https://evil`, `javascript:alert(1)`, `/%2F%2Fevil`, `` (empty) → `/`.

## 401 body for browser clients

`{"error":"unauthenticated","code":"unauthenticated","loginUrl":"/auth/login","requestId":"…"}` — `loginUrl` is `RoutePaths.prefix + "/login"` so SPAs can redirect. API-key clients (`Credential`) receive the same body without `loginUrl`.
