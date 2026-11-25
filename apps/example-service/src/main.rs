//! Reference service: `mbr-config` settings → `mbr-telemetry` → `mbr-server-layers` hardening →
//! `mbr-spa` (optional) → `mbr-server` with health probes, graceful drain and optional TLS.
//! The HTTP routes live in `lib.rs`; configuration in `settings.rs`.

mod settings;

use clap::Parser;
use example_service::events;
use mbr_config::{Exit, Loader, StartError, StartResult};
use mbr_events_nats::Bus;
use mbr_server::tls::{RedirectListener, TlsAcceptorConfig, TlsListener};
use mbr_server::{HealthRoutes, ServeOptions, serve_with, shutdown_signal};
use mbr_server_layers::Hardening;
use mbr_spa::StaticSite;
use mbr_testkit::SystemClock;
use settings::{Cli, Command, Settings};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> Exit {
    let cli = Cli::parse();
    // Before any configuration, telemetry or listener: the SDL needs none of them.
    if let Some(Command::ExportSchema(args)) = &cli.command {
        return match mbr_graphql_axum::export::run_export(&example_service::schema::sdl(), args) {
            Ok(()) => Exit::from_code(std::process::ExitCode::SUCCESS),
            Err(e) => {
                eprintln!("{e}");
                Exit::from_code(std::process::ExitCode::FAILURE)
            }
        };
    }
    // `APP_CONFIG=path/to.toml` is picked up by `.env()`; no file is required.
    let loader = Loader::new("APP")
        .env()
        .env_ignore(mbr_telemetry::env::PREFIXED_KEYS)
        .cli(&cli);
    if matches!(cli.command, Some(Command::CheckConfig)) {
        return Exit::from_code(mbr_config::run_check_config::<Settings, _>(loader));
    }
    run(cli, loader).await.into()
}

/// `--blob-dir` / `BLOB_DIR`: open the `FsBlobStore` (0700/0600, atomic writes) when set.
async fn open_blobs(
    dir: Option<&std::path::Path>,
) -> Result<Option<mbr_blob_fs::FsBlobStore>, StartError> {
    let Some(dir) = dir else {
        return Ok(None);
    };
    mbr_blob_fs::FsBlobStore::open(dir)
        .await
        .map(Some)
        .map_err(|e| StartError::dependency(format!("blob dir {}", dir.display()), e))
}

/// `--uploads-dir` / `UPLOADS_DIR` (default under the OS temp directory): the upload routes.
async fn open_uploads(dir: Option<&std::path::Path>) -> Result<axum::Router, StartError> {
    let dir = dir.map_or_else(example_service::uploads::default_dir, ToOwned::to_owned);
    example_service::uploads::routes(&dir)
        .await
        .map_err(|e| StartError::dependency(format!("uploads dir {}", dir.display()), e))
}

/// `--master-key-file` / `MASTER_KEY_FILE`: build the `Sealer` and prove it with one round trip
/// on a demo binding, so a wrong or unreadable key fails startup instead of the first write.
fn open_sealer(path: Option<&std::path::Path>) -> Result<Option<mbr_seal::Sealer>, StartError> {
    let Some(path) = path else {
        return Ok(None);
    };
    let key = mbr_seal::MasterKey::from_file(path, false).map_err(StartError::other)?;
    let sealer = mbr_seal::Sealer::builder(mbr_seal::KeyRing::new(1, key)).build();
    let binding = mbr_seal::RecordBinding {
        table: "startup_self_test",
        id: "0",
        tenant: None,
        schema_version: 1,
    };
    let blob = sealer
        .seal(&binding, b"self-test")
        .map_err(StartError::other)?;
    let back = sealer.open(&binding, &blob).map_err(StartError::other)?;
    if back.as_slice() != b"self-test" {
        return Err(StartError::other(mbr_seal::SealError::Tampered));
    }
    Ok(Some(sealer))
}

/// `NATS_*`: connect (or fall back to memory where allowed) and provision the `ORDERS` stream.
async fn open_bus(
    args: mbr_events_nats::NatsArgs,
    clock: &Arc<dyn mbr_testkit::Clock>,
) -> Result<Bus, StartError> {
    let cfg = args.into_config().map_err(StartError::other)?;
    let bus = Bus::from_config(&cfg, Arc::clone(clock))
        .await
        .map_err(|e| StartError::dependency("nats", e))?;
    if let Bus::Nats(nats) = &bus {
        nats.ensure_stream(&events::stream_spec())
            .await
            .map_err(|e| StartError::dependency("nats stream ORDERS", e))?;
    }
    Ok(bus)
}

/// Stop the mailer and the outbox relay, wait for both, then drain NATS: runs after the HTTP
/// listener drained.
async fn stop_events(
    bus: &Bus,
    mailer: tokio::task::JoinHandle<mbr_events_core::Result<()>>,
    outbox: Option<events::OutboxRelay>,
) {
    match mailer.await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => tracing::warn!(error = %e, "mailer loop ended with an error"),
        Err(e) => tracing::warn!(error = %e, "mailer task panicked"),
    }
    if let Some(relay) = outbox
        && let Err(e) = relay.task.await
    {
        tracing::warn!(error = %e, "outbox relay task panicked");
    }
    if let Bus::Nats(nats) = bus
        && let Err(e) = nats.drain().await
    {
        tracing::warn!(error = %e, "nats drain failed");
    }
}

/// Hard checks for the optional stores that were configured.
fn optional_checks(
    mut checks: mbr_health::HealthChecksBuilder,
    store: Option<example_service::auth::AuthStore>,
    db: Option<mbr_store_postgres::PgStore>,
    blobs: Option<mbr_blob_fs::FsBlobStore>,
) -> mbr_health::HealthChecksBuilder {
    if let Some(store) = store {
        checks = checks.hard("auth-store", store);
    }
    if let Some(db) = db {
        checks = checks.hard("postgres", db);
    }
    if let Some(blobs) = blobs {
        checks = checks.hard("blob", blobs);
    }
    checks
}

fn seal_label(sealer: Option<&mbr_seal::Sealer>) -> String {
    sealer.map_or_else(
        || "off".to_owned(),
        |s| format!("v{}", s.ring().primary_version()),
    )
}

const fn database_label(has_pg: bool, configured: bool) -> &'static str {
    if has_pg {
        "postgres"
    } else if configured {
        "configured"
    } else {
        "none"
    }
}

fn auth_label(auth: Option<&mbr_auth_axum::AuthState>) -> &'static str {
    match auth {
        Some(a) if !a.providers.is_empty() && a.has_passkeys() => "oidc+passkeys",
        Some(a) if a.has_passkeys() => "passkeys",
        Some(_) => "oidc",
        None => "off",
    }
}

/// Serve plain, or over TLS with the optional `redirect_port` listener answering `301`s.
async fn serve(
    tls: Option<&mbr_config::types::TlsConfig>,
    listener: TcpListener,
    addr: std::net::SocketAddr,
    router: axum::Router,
    opts: ServeOptions,
) -> Result<(), StartError> {
    let Some(tls) = tls else {
        return Ok(serve_with(listener, router, shutdown_signal(), opts).await?);
    };
    if let Some(port) = tls.redirect_port {
        let redirect = RedirectListener::bind(std::net::SocketAddr::new(addr.ip(), port))
            .await?
            .redirect_target_port(addr.port());
        tokio::spawn(redirect.serve(shutdown_signal()));
    }
    let listener = TlsListener::new(listener, &TlsAcceptorConfig::from_config(tls)?)?;
    Ok(serve_with(listener, router, shutdown_signal(), opts).await?)
}

/// Runtime flags (`FLAGS_FILE`, `FLAG_*`), one snapshot per request for handlers and GraphQL
/// alike. `/graphql` is hardened by `GRAPHQL_*` (limits, introspection, `GraphiQL`); with login
/// on, its `me` query reads the session cookie.
async fn with_flags_and_graphql(
    api: axum::Router,
    auth: Option<&mbr_auth_axum::AuthState>,
) -> Result<axum::Router, StartError> {
    let flags = example_service::flags::store(mbr_config::ProcessEnv)
        .await
        .map_err(StartError::other)?;
    Ok(api
        .route(
            "/api/flags",
            axum::routing::get(example_service::flags::handler),
        )
        .merge(example_service::schema::router_with_auth(
            Arc::clone(&flags),
            auth,
        )?)
        .layer(mbr_flags::axum::FlagsLayer::new(flags)))
}

/// Logs the Downward API identity from `templates/k8s`; absent outside a pod (not an error).
fn log_pod_identity() {
    match mbr_kube::PodEnv::from_env() {
        Ok(pod) => {
            tracing::info!(pod = %pod.pod_name, namespace = %pod.pod_namespace, node = ?pod.node_name, "running in a pod");
        }
        Err(e) => tracing::debug!(error = %e, "no pod identity"),
    }
}

async fn run(cli: Cli, loader: Loader) -> StartResult {
    let settings: Settings = loader.load()?;
    // Telemetry never blocks startup: a bad or unreachable collector degrades to console logs.
    let guard = mbr_telemetry::init(settings::telemetry_config(&settings.otel));
    let database = settings::database_config(cli.database)?;
    tracing::info!(
        exporting = mbr_telemetry::is_exporting(),
        addr = %settings.listen.addr,
        "configuration loaded"
    );
    log_pod_identity();

    // Routes: API, then hardening layers around everything, then the SPA as the fallback.
    let readiness = events::readiness();
    readiness.set("synced", true); // a real service flips this after its first sync
    // Login is optional: `OIDC_ISSUER` and/or `PASSKEYS_ENABLED` (+ `PUBLIC_ORIGIN`) turn on
    // `/auth/*`, `/api/me`, CSRF and the sign-in rate limit. `DATABASE_URL` picks the session
    // store (Postgres, SQLite, or memory when unset).
    let (auth, store) = example_service::auth::from_env(&mbr_config::ProcessEnv, database.as_ref())
        .await?
        .unzip();
    // Application tables: `PgStore` migrates `./migrations` as the owner role at startup and
    // serves as `DATABASE_APP_ROLE`; SQLite URLs leave it `None`.
    let db = example_service::db::connect(database.as_ref()).await?;
    // Resumable uploads at `/api/uploads` (`--uploads-dir`), behind login like the rest of the API.
    let mut api = example_service::api().merge(open_uploads(cli.uploads_dir.as_deref()).await?);
    if let Some(auth) = &auth {
        api = example_service::auth::with_auth(api, auth);
    }
    // Machine clients: `BEARER_ISSUER` + `BEARER_JWKS_URL` put `/api/admin` behind a bearer
    // verifier requiring the `admin` scope; keys are fetched lazily and watched by `auth-jwks`.
    let bearer = example_service::auth::bearer_from_env(&mbr_config::ProcessEnv)?;
    let api = match &bearer {
        Some(verifier) => example_service::auth::with_admin(api, Arc::clone(verifier)),
        None => api,
    };
    // `--blob-dir` / `BLOB_DIR`: an `FsBlobStore` (0700/0600, atomic writes) as a hard check.
    let blobs = open_blobs(cli.blob_dir.as_deref()).await?;
    // `--master-key-file` / `MASTER_KEY_FILE`: a `Sealer` for column encryption, self-tested.
    let sealer = open_sealer(cli.master_key_file.as_deref())?;
    // `NATS_URL` → JetStream (stream `ORDERS` provisioned here, mailer consumer below). Unset
    // in a debug build → in-memory bus, so local runs and tests need no broker.
    let clock: Arc<dyn mbr_testkit::Clock> = Arc::new(SystemClock);
    let bus = open_bus(cli.nats, &clock).await?;
    // With Postgres, `POST /orders` goes through the transactional outbox (`OUTBOX_*`).
    let outbox = events::spawn_outbox(db.as_ref(), &bus, clock.clone())?;
    let api = api.merge(events::routes(events::EventsState {
        publisher: mbr_events_core::boxed_publisher(bus.clone()),
        clock: clock.clone(),
        outbox: outbox.as_ref().map(|o| o.state.clone()),
    }));
    let api = with_flags_and_graphql(api, auth.as_ref()).await?;
    let mut router = Hardening::from_env()?
        .origin_policy(Some(example_service::uploads::origin_policy()))
        .apply(api);
    // `./dist` is optional; a directory named explicitly (`--static-dir`, `STATIC_DIR`) must exist.
    if let Some(site) = StaticSite::try_from_args(&cli.static_dir)? {
        router = router.fallback_service(site.into_service());
    }

    let listener = TcpListener::bind(settings.listen.addr)
        .await
        .map_err(|e| StartError::dependency(format!("bind {}", settings.listen.addr), e))?;
    let addr = listener
        .local_addr()
        .map_err(|e| StartError::dependency("listener address", e))?;
    // `database` is the auth store's URL; `db` is the application store (Postgres only).
    println!(
        "{} {} listening on {addr} (tls {}, database {}, auth {}, auth store {}, bearer {}, bus {}, outbox {}, seal {})",
        env!("CARGO_PKG_NAME"),
        env!("CARGO_PKG_VERSION"),
        if settings.tls.is_some() { "on" } else { "off" },
        database_label(db.is_some(), database.is_some()),
        auth_label(auth.as_ref()),
        store
            .as_ref()
            .map_or("none", example_service::auth::AuthStore::kind),
        if bearer.is_some() { "on" } else { "off" },
        if bus.is_memory() { "memory" } else { "nats" },
        if outbox.is_some() { "on" } else { "off" },
        seal_label(sealer.as_ref()),
    );

    // The auth store is a hard check: a service that cannot read sessions is not ready.
    let mut checks = optional_checks(example_service::checks(readiness.clone()), store, db, blobs);
    if let Some(verifier) = &bearer {
        checks = checks.soft("auth-jwks", example_service::auth::jwks_health(verifier));
    }
    // The bus is a hard check: an order that cannot be published is a failed request. The
    // outbox backlog is soft: orders are safe in Postgres, delivery is merely late.
    checks = checks.hard("nats", bus.clone());
    if let Some(relay) = &outbox {
        checks = checks.soft("outbox", relay.health.clone());
    }
    // The mailer consumer owns `consumer:mailer` in `readiness`; it goes false when the loop
    // stops. The loop is stopped from the shutdown hook and awaited after the listener drains.
    let (stop_mailer, mailer_stopped) = tokio::sync::oneshot::channel::<()>();
    let stop_outbox = outbox.as_ref().map(|o| o.shutdown.clone());
    let mailer = events::spawn_mailer(&bus, readiness, clock, async move {
        drop(mailer_stopped.await);
    })?;
    let opts = ServeOptions::default()
        .drain_timeout(Duration::from_secs(settings.drain_timeout_secs))
        .health(HealthRoutes::new(checks))
        .telemetry(guard)
        .on_shutdown(move || {
            let _ = stop_mailer.send(());
            if let Some(token) = stop_outbox {
                token.cancel();
            }
        });

    let opts = match &auth {
        Some(auth) => {
            let auth = auth.clone();
            opts.on_shutdown(move || auth.shutdown())
        }
        None => opts,
    };

    serve(settings.tls.as_ref(), listener, addr, router, opts).await?;
    // Shutdown sequence: listener drained → mailer loop stopped (flag false) and outbox relay
    // finished its last pass → NATS drained.
    stop_events(&bus, mailer, outbox).await;
    Ok(())
}
