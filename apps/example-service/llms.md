## Purpose
Reference wiring of the mbround18-shared crates into one axum service: `settings.rs` (mbr-config `Loader`, `check-config`, exit codes), `lib.rs` (the `Router`: `/api/hello`, `/api/slow`, `/api/boom` via `mbr-errors`, health checks for `mbr-health`) and `auth.rs` (optional login via `mbr-auth-oidc` and/or `mbr-auth-passkeys` + `mbr-auth-axum`: `/auth/*` routes, `CsrfLayer`, `/api/me` behind `SessionUser`, `RateLimitLayer` keyed only on the anonymous sign-in routes), `/api/admin` behind `mbr-auth-jwt`'s `BearerLayer` requiring the `admin` scope `db.rs` (optional `mbr-store-postgres` `PgStore` with the embedded `./migrations`, hard health check `postgres`), `flags.rs` (`mbr-flags` `FlagStore<ExampleFlags>` from `FLAGS_FILE` and `FLAG_*`, `GET /api/flags`), `schema.rs` (`mbr-graphql-axum` `/graphql` with a flag-driven `greeting` query, a `setNote` mutation and a `ticks` subscription, `/graphql/schema-hash` from `build.rs`, and the `export-schema` subcommand; `tests/schema_contract.rs` guards `packages/contracts/schema.graphql`), `events.rs` (`mbr-events-nats` `Bus::from_env`, the `ORDERS` stream, `POST /orders` publishing `OrderPlaced` directly or through the `mbr-events-outbox` relay when Postgres is configured, the `mailer` `ConsumerLoop` with readiness flag `consumer:mailer`, health checks `nats` and `outbox`) and `main.rs` (`mbr-telemetry` init, `mbr-server-layers` hardening, optional `mbr-spa` fallback, `mbr-server` with `HealthRoutes`, drain, optional TLS + redirect listener). Copy what you need.

## When not to use
- Never depend on this crate. It is a worked example, not a library.

## Features
None.

## Environment
| Variable | Default | Meaning |
|---|---|---|
| `PORT`, `HOST` | `8080`, `0.0.0.0` | Listen address (mbr-config `ListenArgs`). |
| `STATIC_DIR` | `./dist` | SPA directory (`mbr-spa`); absent default = API only. |
| `TLS_CERT`, `TLS_KEY`, `TLS_REDIRECT_PORT`, `PROXY_PROTOCOL_TRUSTED` | unset | TLS listener and redirect (`mbr-server` feature `tls`). |
| `SHUTDOWN_DRAIN_TIMEOUT`, `BODY_LIMIT_BYTES`, `CORS_ALLOWED_ORIGINS`, ... | see `docs/guides/server.md` | `mbr-server` / `mbr-server-layers` knobs (`drain_timeout_secs` in `Settings` wins over `SHUTDOWN_DRAIN_TIMEOUT` here). |
| `APP_CONFIG` | unset | TOML settings file; must exist if set. |
| `APP_*__*` | | Any `Settings` key, e.g. `APP_LISTEN__PORT=9000`, `APP_DRAIN_TIMEOUT_SECS=30`. |
| `OTEL_*`, `APP_LOG`, `APP_LOG_FORMAT` | | Telemetry (`mbr-telemetry`). |
| `DATABASE_URL` (`_FILE`, `_BASE64`) | unset | Auth session store: `postgres://` → `PgAuthStore`, `sqlite://path` → `SqliteAuthStore`, unset → in-memory (lost on restart). Migrations run at startup (`OWNER_DATABASE_URL` for Postgres DDL if the app role cannot). Registered as the hard health check `auth-store`. A `postgres://` URL also opens the application `PgStore` (`db.rs`): `./migrations` run as `OWNER_DATABASE_URL` (or the app URL) at startup, pooled connections `SET ROLE` to `DATABASE_APP_ROLE`, non-loopback hosts need TLS; hard health check `postgres`. |
| `NATS_URL`, `NATS_CREDS_FILE` / `NATS_TOKEN` / …, `NATS_TLS_CA_FILE`, `NATS_DANGER_PLAINTEXT` | unset | JetStream (`mbr-events-nats`, TLS required). Unset in a debug build → in-memory bus with one warning; unset in release → exit 2 unless `NATS_ALLOW_INLINE_FALLBACK=true`. Hard health check `nats`; `/readyz` waits on `consumer:mailer`. |
| `NATS_CONSUMER_*` | see `docs/guides/events.md` | Mailer consumer tuning (`ConsumerSpec::from_env`). |
| `OUTBOX_*` | see `docs/guides/events.md` | Outbox relay (`mbr-events-outbox`) when `DATABASE_URL` is `postgres://`; soft health check `outbox`. |
| `OIDC_ISSUER` | unset | Turns OIDC login on. Discovery runs at startup; an unreachable issuer is exit 3. |
| `PASSKEYS_ENABLED` | unset | `1`/`true` turns passkey registration and sign-in on (`/auth/passkeys/*`, `/auth/recovery*`). Without `OIDC_ISSUER` the service is passkey-only: `/auth/login` is 503 and 401 bodies point at `/auth/passkeys/login/start`. |
| `PUBLIC_ORIGIN` | required with `OIDC_ISSUER` or `PASSKEYS_ENABLED` | Browser-facing origin (`https://app.example`); cookie scope, redirect URI, CSRF origin and the passkey relying-party origin. |
| `OIDC_CLIENT_ID`, `OIDC_CLIENT_SECRET` (`_FILE`), `OIDC_SCOPES`, ... | see mbr-auth-oidc | Client registration (`OidcConfig::from_env`). |
| `BEARER_ISSUER`, `BEARER_JWKS_URL` | unset | Turns `/api/admin` on for machine clients: access tokens from this issuer (`JwksCache` over `ReqwestFetch`, keys fetched on first use) with the `admin` scope; 401 carries a `WWW-Authenticate` challenge, 403 `insufficient_scope` names the scope. Registered as the soft health check `auth-jwks`. |
| `BEARER_RESOURCE` | `PUBLIC_ORIGIN` | Audience access tokens must carry; one of the two is required with `BEARER_ISSUER`. |
| `GRAPHQL_MAX_DEPTH`, `GRAPHQL_MAX_COMPLEXITY`, `GRAPHQL_INTROSPECTION`, `GRAPHQL_PLAYGROUND` | `12`, `1000`, debug only, `false` | `/graphql` limits and toggles (`mbr-graphql-axum`). |
| `FLAGS_FILE` | unset | TOML or JSON flags file, reloaded on change (`mbr-flags` `watch`). |
| `FLAG_<NAME>` | unset | One flag, e.g. `FLAG_NEW_CHECKOUT=true`, `FLAG_GREETING=hi`; wins over the file. |
| `PASSKEY_RP_ID`, `PASSKEY_RP_NAME`, `PASSKEY_CHALLENGE_TTL_SECS`, `PASSKEY_DANGER_UV_PREFERRED` | see mbr-auth-passkeys | Relying party (`PasskeyConfig::from_env`); defaults derive from `PUBLIC_ORIGIN`. |

## Wiring example
```rust
async fn run(cli: Cli, loader: Loader) -> StartResult {               // main.rs
    let settings: Settings = loader.load()?;                          // defaults < APP_CONFIG < APP_* < flags
    let guard = mbr_telemetry::init(settings::telemetry_config(&settings.otel));
    let readiness = Readiness::flags(&["synced"]);
    let (auth, store) = example_service::auth::from_env(&ProcessEnv, database.as_ref()).await?.unzip(); // None without OIDC_ISSUER/PASSKEYS_ENABLED
    let api = auth.as_ref().map_or_else(example_service::api, |auth| {
        example_service::auth::with_auth(example_service::api(), auth)  // /auth/*, CsrfLayer, /api/me
    });
    let mut router = Hardening::from_env()?.apply(api);               // hardening stays outermost
    if let Some(site) = StaticSite::try_from_args(&cli.static_dir)? {
        router = router.fallback_service(site.into_service());
    }
    let listener = TcpListener::bind(settings.listen.addr).await
        .map_err(|e| StartError::dependency("bind", e))?;             // exit 3
    println!("{} listening on {}", env!("CARGO_PKG_NAME"), listener.local_addr()?);
    let opts = ServeOptions::default()
        .drain_timeout(Duration::from_secs(settings.drain_timeout_secs))
        .health(HealthRoutes::new(example_service::checks(readiness)))
        .telemetry(guard);
    let opts = match &auth {                                          // stop the session sweeper
        Some(auth) => { let auth = auth.clone(); opts.on_shutdown(move || auth.shutdown()) }
        None => opts,
    };
    match settings.tls {
        None => serve_with(listener, router, shutdown_signal(), opts).await?,
        Some(tls) => {
            let tls_listener = TlsListener::new(listener, &TlsAcceptorConfig::from_config(&tls)?)?;
            serve_with(tls_listener, router, shutdown_signal(), opts).await?;
        }
    }
    Ok(())
}
```

## Test adapter
None. `tests/http.rs` drives `app()` in memory with `mbr_testkit_http`; `tests/auth.rs` drives `app_with_auth()` with `mbr_auth_testkit::{FakeProvider, SessionJar, SoftAuthenticator}` (login → `/api/me` → CSRF-gated logout; passkey registration → passkey-only sign-in; passkey-only deployment; spec 016: `GET /api/ops` behind `#[require_role("admin")]` answers 401/403 `insufficient_role`/200, and `POST /api/deploy` behind `#[require_approval]` walks `passkey_required` → `approval_required` → approved 200 → replayed `approval_invalid`); `tests/check_config.rs`, `tests/telemetry_degrades.rs` and `tests/graceful_shutdown.rs` run the built binary (`env_clear()`, `--port 0`, address read from the banner, `kill -TERM`, exit 0 with the in-flight response completed); see `templates/Dockerfile` and CI for the image.
