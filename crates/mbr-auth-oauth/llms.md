## Purpose
OAuth 2.0 social-login `IdentityProvider`s for `mbr-auth-core`: `GitHub` (`/user`, `/user/emails`, primary verified email, optional `ALLOWED_ORGS` membership gate) and `Discord` (`/users/@me`, optional `REQUIRED_GUILD`, optional guild roles exposed as the `guild_roles` claim for role mapping). Both use PKCE + state, an origin-locked `OAuthClient`, and map profiles onto `Identity` with issuer `GITHUB_ISSUER` / `DISCORD_ISSUER`.

## When not to use
- Do not use when the provider offers OIDC (Keycloak, rauthy, Google, Entra); `mbr-auth-oidc` verifies an ID token instead of trusting a profile call.
- Do not expect refresh from GitHub; GitHub OAuth apps issue non-expiring tokens and `refresh` is always `Rejected`, so the session policy, not the provider, bounds lifetime.
- Do not call the GitHub or Discord API with the stored access token from your own code; the token is kept only for refresh/logout and is not exposed.

## Features
- `github` (default): `GitHub`, `GitHubConfig`, `DEFAULT_GITHUB_SCOPES` (`read:user user:email`).
- `discord` (default): `Discord`, `DiscordConfig`, `DEFAULT_DISCORD_SCOPES` (`identify email`), `GUILD_ROLES_CLAIM`.

## Environment
Prefix `GITHUB_` or `DISCORD_` (`from_env_prefixed` for another prefix).

| Variable | Default | Meaning |
|---|---|---|
| `<P>_CLIENT_ID` | required | OAuth app client id |
| `<P>_CLIENT_SECRET` (`_FILE`, `_BASE64`) | required | Client secret |
| `<P>_REDIRECT_URL` | `<PUBLIC_ORIGIN>/auth/callback` | Registered callback |
| `<P>_SCOPES` | provider default | Comma/space-separated |
| `<P>_ROLES_CLAIM`, `<P>_ROLE_OWNER`, `<P>_ROLE_ADMIN`, `<P>_ROLE_USER`, `<P>_ROLE_REQUIRED` | generic | Same role mapping as `OIDC_*` |
| `GITHUB_ALLOWED_ORGS` | unset | Logins must belong to one of these orgs (403 `not_a_member`) |
| `GITHUB_OAUTH_URL`, `GITHUB_API_URL` | github.com | GitHub Enterprise endpoints |
| `DISCORD_REQUIRED_GUILD` | unset | Guild id the user must be in |
| `DISCORD_GUILD_ROLES` | `false` | Fetch guild member roles into the `guild_roles` claim (needs `guilds.members.read`) |
| `DISCORD_BASE_URL` | discord.com | API base |

## Wiring example
```rust
use std::sync::Arc;
use mbr_auth_oauth::{Discord, DiscordConfig, GitHub, GitHubConfig};
use mbr_testkit::{Clock, SystemClock};
use url::Url;

fn providers(lookup: &impl mbr_config::Lookup, origin: &Url) -> Result<(GitHub, Discord), mbr_auth_oauth::OAuthError> {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let github = GitHub::new(GitHubConfig::from_env(lookup, origin)?)?;
    let mut discord_cfg = DiscordConfig::from_env(lookup, origin)?;
    discord_cfg.claims.roles.claim = mbr_auth_oauth::GUILD_ROLES_CLAIM.into(); // map guild roles
    let discord = Discord::new(discord_cfg)?;
    let _ = clock;
    Ok((github, discord))
}
// AuthState::builder(origin).provider(github) ...; one provider per AuthState, mount two
// states under different prefixes (`RoutePaths::new("/auth/github")`) for both.
```

## Test adapter
`mbr_auth_testkit::start_oauth(&fake, Flavor::GitHub | Flavor::Discord)` (feature `wiremock`) serves token, profile, emails and guild endpoints shaped like the real APIs over a `FakeProvider`; `provider_conformance!` runs twice (`tests/conformance.rs`). Stage a login with `fake.stage_code(code, ClaimsBuilder::new("12345").email(..).build())`.
