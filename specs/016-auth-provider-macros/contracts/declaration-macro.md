# Contract: `#[auth_providers]`

## Grammar

```text
#[auth_providers( entry ( , entry )* ,? )]
<vis> struct <Name>;                       // unit struct only

entry  := kind ( "(" args ")" )?
kind   := oidc | github | discord | google | passkeys
args   := arg ( , arg )*
arg    := name = "<id>"                     // default: kind name ("oidc" for oidc)
        | display = "<text>"                // default: title-cased id
        | preset = keycloak | generic       // oidc only; default keycloak
```

Example:

```rust
use mbr_auth_providers::auth_providers;

#[auth_providers(oidc(name = "keycloak"), github, google, passkeys)]
pub struct Auth;
```

## Generated items

- `impl ::mbr_auth_providers::Declaration for Auth { const SPECS: &[ProviderSpec] = &[..]; }`
- `impl Auth { pub fn specs() -> &'static [ProviderSpec]; pub async fn from_env(public_origin: &Url) -> Result<LoadedProviders, ProviderLoadError>; pub async fn from_lookup(lookup: &impl Lookup, public_origin: &Url) -> Result<LoadedProviders, ProviderLoadError>; }`

No axum or tower path appears in the expansion.

## Compile errors (trybuild, FR-005)

| Input | Error (span on the offending token) |
|---|---|
| `#[auth_providers(okta)]` | ``unknown provider kind `okta`; expected one of: oidc, github, discord, google, passkeys`` |
| `#[auth_providers(github, github)]` | ``duplicate provider id `github`; give one a `name = "..."` `` |
| `oidc(name = "Key Cloak")` | `provider id must match [a-z][a-z0-9-]{0,31}` |
| `github(preset = keycloak)` | ```preset` is only valid for oidc`` |
| `#[auth_providers()]` | `declare at least one provider` |
| on an enum or a struct with fields | `#[auth_providers] goes on a unit struct: `pub struct Auth;`` |
| `passkeys` without the `passkeys` feature of `mbr-auth-providers` | ``passkeys declared but the `passkeys` feature of mbr-auth-providers is off`` |
| `github` without the `github` feature (likewise `discord`; `oidc` and `google` need `oidc`) | ``provider `github` needs the `github` feature of mbr-auth-providers`` |

Feature-gated kinds are checked by expanding to `::mbr_auth_providers::__require_feature_<kind>!()`. That macro exists either as a no-op or as a `compile_error!`, depending on the feature.
