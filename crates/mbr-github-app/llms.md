## Purpose
GitHub App credentials for services that act as an app rather than a user: `GitHubAppConfig` (app id, RS256 private key as `SecretBox<Vec<u8>>`, API URL, optional default installation), `AppJwt::mint` (10 min app JWT, 60 s skew), and `InstallationTokens::token(installation_id)` which exchanges the JWT for an installation access token, caches it per installation, refreshes `REFRESH_MARGIN` (5 min) before expiry and single-flights concurrent refreshes. `GitHubAppError` codes: `invalid_config`, `upstream_rejected`, `upstream_unavailable`.

## When not to use
- Do not use for "Sign in with GitHub"; that is `mbr-auth-oauth`'s `GitHub` provider.
- Do not use a personal access token where an app fits; installation tokens expire hourly and are scoped to the installation's repositories.
- Do not mint one JWT per request; `InstallationTokens` is the cache, keep one per process in an `Arc`.
- Do not log the token or pass it to another host; `token()` returns a `SecretString` and the client is pinned to `GITHUB_API_URL`.

## Features
None.

## Environment
| Variable | Default | Meaning |
|---|---|---|
| `GITHUB_APP_ID` | required | Numeric app id (`iss`) |
| `GITHUB_APP_PRIVATE_KEY` (`_FILE`, `_BASE64`) | required | PEM RSA key from the app settings page |
| `GITHUB_APP_INSTALLATION_ID` | unset | Default installation for `default_token()` |
| `GITHUB_API_URL` | `https://api.github.com` | GitHub Enterprise API base |

## Wiring example
```rust
use std::sync::Arc;
use mbr_github_app::{GitHubAppConfig, InstallationTokens};
use mbr_testkit::{Clock, SystemClock};
use secrecy::ExposeSecret;

async fn list_repos(lookup: &impl mbr_config::Lookup) -> Result<(), mbr_github_app::GitHubAppError> {
    let cfg = GitHubAppConfig::from_env(lookup)?;
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let tokens = Arc::new(InstallationTokens::new(cfg, clock)?);
    let token = tokens.default_token().await?;               // or tokens.token(installation_id)
    let _bearer = format!("Bearer {}", token.expose_secret()); // for octocrab / reqwest to GITHUB_API_URL
    // On a 401 from GitHub: tokens.invalidate(installation_id) and retry once.
    Ok(())
}
```

## Test adapter
`mbr_auth_testkit::github_app_test_key()` is a fixed RSA key; `InstallationTokens::with_client(cfg, clock, reqwest_client)` plus a `wiremock::MockServer` standing in for `GITHUB_API_URL` (`tests/installation.rs`) covers mint, cache hit, refresh at the margin, 401 → `upstream_rejected`, 503 → `upstream_unavailable`. `AppJwt::mint_once(&cfg, &clock)` produces a JWT to decode in assertions.
