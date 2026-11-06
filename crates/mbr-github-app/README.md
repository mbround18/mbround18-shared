# mbr-github-app

Mint GitHub App JWTs and installation access tokens, cached until shortly before expiry.

```toml
[dependencies]
mbr-github-app = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.1.0" }
```

## What is in the box

- `GitHubAppConfig::from_env` reads `GITHUB_APP_ID`, `GITHUB_APP_PRIVATE_KEY` (or `_FILE` /
  `_BASE64`), optional `GITHUB_APP_INSTALLATION_ID` and `GITHUB_API_URL` (default
  `https://api.github.com`; `https` only, except `http` on loopback for tests).
- `AppJwt` parses the RSA key once and mints RS256 JWTs with `iss = app_id`, `iat = now - 60 s`,
  `exp = now + 540 s`, through `mbr_auth_jwt::sign`.
- `InstallationTokens` exchanges that JWT for installation tokens
  (`POST /app/installations/{id}/access_tokens`) and caches each one until five minutes before
  GitHub's `expires_at`. Concurrent callers for the same installation share one mint.
  `token_for_owner` resolves `GET /orgs/{owner}/installation`, then `/users/{owner}/installation`.
  `invalidate` drops a token GitHub stopped accepting.
- `GitHubAppError`: `Key` (bad PEM), `Api { status }` (404, 422 …), `Upstream` (unreachable,
  5xx, or 401 for the app JWT), `Config`. No message carries a key, a token or a response body.

```rust
let cfg = GitHubAppConfig::from_env(&mbr_config::ProcessEnv)?;
let tokens = Arc::new(InstallationTokens::new(cfg, Arc::new(SystemClock))?);
let token = tokens.token_for_owner("mbround18").await?;
```

Guide: [`docs/guides/auth.md`](../../docs/guides/auth.md). Spec: [`specs/006-auth`](../../specs/006-auth/spec.md).
