## Purpose
Reference wiring of the mbround18-shared crates into one axum service: `settings.rs` (mbr-config `Loader`, `check-config`, exit codes), `lib.rs` (the `Router`: `/api/hello`, `/api/slow`, `/api/boom` via `mbr-errors`, health checks for `mbr-health`) and `auth.rs` (optional OIDC login via `mbr-auth-oidc` + `mbr-auth-axum`: `/auth/*` routes, `CsrfLayer`, `/api/me` behind `SessionUser`) and `main.rs` (`mbr-telemetry` init, `mbr-server-layers` hardening, optional `mbr-spa` fallback, `mbr-server` with `HealthRoutes`, drain, optional TLS + redirect listener). Copy what you need.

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
| `DATABASE_URL` (`_FILE`, `_BASE64`) | unset | Optional database; see mbr-config. |
| `OIDC_ISSUER` | unset | Turns login on. Discovery runs at startup; an unreachable issuer is exit 3. |
| `PUBLIC_ORIGIN` | required with `OIDC_ISSUER` | Browser-facing origin (`https://app.example`); cookie scope, redirect URI and CSRF origin. |
| `OIDC_CLIENT_ID`, `OIDC_CLIENT_SECRET` (`_FILE`), `OIDC_SCOPES`, ... | see mbr-auth-oidc | Client registration (`OidcConfig::from_env`). |

## Wiring example
```rust
async fn run(cli: Cli, loader: Loader) -> StartResult {               // main.rs
    let settings: Settings = loader.load()?;                          // defaults < APP_CONFIG < APP_* < flags
    let guard = mbr_telemetry::init(settings::telemetry_config(&settings.otel));
    let readiness = Readiness::flags(&["synced"]);
    let auth = example_service::auth::from_env(&ProcessEnv).await?;    // None without OIDC_ISSUER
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
None. `tests/http.rs` drives `app()` in memory with `mbr_testkit_http`; `tests/auth.rs` drives `app_with_auth()` with `mbr_auth_testkit::{FakeProvider, SessionJar}` (login → `/api/me` → CSRF-gated logout); `tests/check_config.rs`, `tests/telemetry_degrades.rs` and `tests/graceful_shutdown.rs` run the built binary (`env_clear()`, `--port 0`, address read from the banner, `kill -TERM`, exit 0 with the in-flight response completed); see `templates/Dockerfile` and CI for the image.
