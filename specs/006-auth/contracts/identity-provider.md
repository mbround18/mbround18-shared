# Contract: `IdentityProvider`

The port every login adapter implements (`mbr-auth-oidc::OidcProvider`, `mbr-auth-oauth::{GitHub, Discord}`, `mbr-auth-testkit::FakeProvider`). No HTTP-framework types appear in the signature; `url::Url` and `SecretString` are the only non-std types.

```rust
pub trait IdentityProvider: Send + Sync + 'static {
    fn name(&self) -> &'static str;
    fn issuer(&self) -> &str;
    fn authorization_url(&self, pending: &PendingLogin) -> Url;
    async fn exchange(&self, code: &str, pending: &PendingLogin) -> Result<VerifiedIdentity, AuthError>;
    async fn refresh(&self, token: &SecretString) -> Result<VerifiedIdentity, RefreshError>;
    fn end_session(&self, verified: &VerifiedIdentity, post_logout_redirect: &Url) -> Option<Url>;
}
```

## Guarantees every implementation MUST provide (verified by `provider_conformance!`)

| # | Rule | Test name in suite |
|---|---|---|
| 1 | `authorization_url` contains `response_type=code`, `client_id`, `redirect_uri`, `state == pending.state`, `code_challenge == pending.pkce_verifier.challenge()`, `code_challenge_method=S256`; OIDC providers also `nonce == pending.nonce` and `scope` containing `openid` | `authorization_url_carries_pkce_state_nonce` |
| 2 | `authorization_url` is deterministic for the same `PendingLogin` (no hidden randomness) | `authorization_url_is_pure` |
| 3 | `exchange` sends `code_verifier == pending.pkce_verifier` to the token endpoint | `exchange_sends_pkce_verifier` |
| 4 | `exchange` with a code the IdP rejects (`invalid_grant`) → `AuthError::InvalidToken` | `exchange_rejected_code` |
| 5 | `exchange` when the IdP is unreachable or 5xx → `AuthError::Upstream` | `exchange_upstream_failure` |
| 6 | OIDC: `exchange` with an ID token whose `nonce` differs from `pending.nonce` → `AuthError::InvalidToken("nonce")`; comparison uses `ct_eq` | `exchange_rejects_nonce_mismatch` |
| 7 | `exchange` applies `ClaimsConfig`: roles mapped, `required` unmet → `AuthError::NotAMember` | `exchange_maps_roles`, `exchange_not_a_member` |
| 8 | `VerifiedIdentity.identity.issuer == self.issuer()` and `user_id()` is stable across logins of the same subject | `identity_is_stable` |
| 9 | `Debug` of `VerifiedIdentity` contains `[REDACTED]` and none of the token strings | `debug_redacts_tokens` |
| 10 | `refresh` with a token the IdP rejects → `RefreshError::Rejected`; network/5xx → `RefreshError::Transient`; providers without refresh (GitHub) → `Rejected` | `refresh_rejected`, `refresh_transient` |
| 11 | `end_session` returns `Some(url)` containing `id_token_hint` and `post_logout_redirect_uri` when the provider has an end-session endpoint; `None` otherwise | `end_session_shape` |
| 12 | Every `exchange` runs inside a `tracing` span `auth.exchange` with `auth.provider` and `auth.issuer`; no span field or event contains a token | `exchange_span_has_no_secrets` (uses `capture_logs`) |

## Adapter-specific behaviour (documented, not in the shared suite)

- `OidcProvider`: discovery once at construction; `https` required unless the issuer host is loopback (`localhost`, `127.0.0.0/8`, `::1`); `prompt=none` added to `authorization_url` when `silent_reauth` is on and `pending.return_to` carries the `?silent=1` marker set by the route; `OIDC_CA_FILE` trusted in addition to webpki roots.
- `GitHub`: identity from `GET /user` (+ `GET /user/emails` for a verified primary email when `user:email` scope granted); `allowed_orgs` gate via `GET /user/orgs`.
- `Discord`: identity from `/users/@me`; guild gate per research R17.
- `FakeProvider`: all behaviour staged in-process; also implements `JwksFetch` so verifiers run against it offline.

## Error mapping to HTTP (in `mbr-auth-axum` callback route)

| `AuthError` | Status | Body `code` |
|---|---|---|
| `InvalidState` | 400 | `invalid_state` |
| `InvalidToken(_)` | 401 | `invalid_token` |
| `NotAMember` | 403 | `not_a_member` |
| `Upstream(_)` | 502 | `upstream_unavailable` |
| `Store(_)` | 500 | `internal` |
