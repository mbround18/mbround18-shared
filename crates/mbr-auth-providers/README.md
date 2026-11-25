# mbr-auth-providers

Declare a service's identity providers once and load them all from the environment:

```rust,ignore
use mbr_auth_providers::auth_providers;

#[auth_providers(oidc(name = "keycloak"), github, google, passkeys)]
pub struct Auth;

let loaded = Auth::from_env(&origin).await?; // every missing setting reported in one error
let auth = mbr_auth_axum::AuthState::builder(origin).providers(loaded).in_memory().finish()?;
```

The registry and loader do not depend on any HTTP framework. `mbr-auth-axum` mounts the loaded providers. See `docs/guides/auth-providers.md`.
