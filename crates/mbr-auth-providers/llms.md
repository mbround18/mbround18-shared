## Purpose
Framework-agnostic provider registry (`ProviderSpec`, `Declaration`, `LoadedProviders`) and async env loader behind `#[auth_providers(..)]`. One declaration yields every enabled OIDC (Keycloak, generic, Google), GitHub, Discord and passkey provider, and configuration errors for all of them come back in one `ProviderLoadError`.

## When not to use
- Do not use for a single hand-built provider; `AuthState::builder(..).provider(p)` is enough.
- Do not use for non-HTTP auth flows; the registry only describes login providers.

## Features
- `oidc` (default): `oidc(..)` and `google` entries.
- `github`, `discord`: the OAuth entries.
- `passkeys`: allow `passkeys` in a declaration.

## Environment
`<ID>` is the provider id uppercased with `-` as `_`.

| Variable | Default | Meaning |
|---|---|---|
| `<ID>_ENABLED` | `true` | Skip the provider when false |
| `<ID>_REDIRECT_URL` | `/auth/<id>/callback` (several providers) or `/auth/callback` (one) | Callback |
| `<ID>_ISSUER` (alias `<ID>_ISSUER_URL`) | required for oidc | Issuer |
| `<ID>_CLIENT_ID`, `<ID>_CLIENT_SECRET` | per kind | Client credentials |

## Wiring example
```rust,ignore
#[mbr_auth_providers::auth_providers(oidc(name = "keycloak"), github)]
pub struct Auth;
let loaded = Auth::from_env(&origin).await?;
```

## Test adapter
`Auth::from_lookup(&map, &origin)` takes any `mbr_config::Lookup`, so tests pass a `HashMap` and a wiremock issuer from `mbr-auth-testkit`.
