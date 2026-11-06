//! Reference service: `mbr-config` settings → `mbr-telemetry` → `mbr-server-layers` hardening →
//! `mbr-spa` (optional) → `mbr-server` with health probes, graceful drain and optional TLS.
//! The HTTP routes live in `lib.rs`; configuration in `settings.rs`.

mod settings;

use clap::Parser;
use mbr_config::{Exit, Loader, StartError, StartResult};
use mbr_health::Readiness;
use mbr_server::tls::{RedirectListener, TlsAcceptorConfig, TlsListener};
use mbr_server::{HealthRoutes, ServeOptions, serve_with, shutdown_signal};
use mbr_server_layers::Hardening;
use mbr_spa::StaticSite;
use settings::{Cli, Command, Settings};
use std::time::Duration;
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> Exit {
    let cli = Cli::parse();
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

    // Routes: API, then hardening layers around everything, then the SPA as the fallback.
    let readiness = Readiness::flags(&["synced"]);
    readiness.set("synced", true); // a real service flips this after its first sync
    let mut router = Hardening::from_env()?.apply(example_service::api());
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
    println!(
        "{} {} listening on {addr} (tls {}, database {})",
        env!("CARGO_PKG_NAME"),
        env!("CARGO_PKG_VERSION"),
        if settings.tls.is_some() { "on" } else { "off" },
        if database.is_some() {
            "configured"
        } else {
            "none"
        },
    );

    let opts = ServeOptions::default()
        .drain_timeout(Duration::from_secs(settings.drain_timeout_secs))
        .health(HealthRoutes::new(example_service::checks(readiness)))
        .telemetry(guard);

    match settings.tls {
        None => serve_with(listener, router, shutdown_signal(), opts).await?,
        Some(tls) => {
            if let Some(port) = tls.redirect_port {
                let redirect = RedirectListener::bind(std::net::SocketAddr::new(
                    settings.listen.addr.ip(),
                    port,
                ))
                .await?
                .redirect_target_port(addr.port());
                tokio::spawn(redirect.serve(shutdown_signal()));
            }
            let listener = TlsListener::new(listener, &TlsAcceptorConfig::from_config(&tls)?)?;
            serve_with(listener, router, shutdown_signal(), opts).await?;
        }
    }
    Ok(())
}
