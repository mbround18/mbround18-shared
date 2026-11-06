# Quickstart: HTTP Server

```toml
[dependencies]
mbr-config = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.1.0", features = ["clap"] }
mbr-server = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.1.0" }
mbr-server-layers = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.1.0" }
mbr-spa = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.1.0", features = ["clap"] }
mbr-telemetry = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.1.0", features = ["config-clap"] }
mbr-health = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.1.0" }
```
```rust
use clap::Parser;
use mbr_config::StartError;
use mbr_config::args::{ListenArgs, OtelArgs, StaticDirArgs};
use mbr_health::HealthChecks;
use mbr_server::{HealthRoutes, ServeOptions, serve_with, shutdown_signal};
use mbr_server_layers::Hardening;
use mbr_spa::StaticSite;
use mbr_telemetry::TelemetryConfig;

#[derive(Parser)]
struct Cli {
    #[command(flatten)]
    listen: ListenArgs,
    #[command(flatten)]
    static_dir: StaticDirArgs,
    #[command(flatten)]
    otel: OtelArgs,
}

#[tokio::main]
async fn main() -> Result<(), StartError> {
    let cli = Cli::parse();
    let guard = mbr_telemetry::init(TelemetryConfig::from(cli.otel));
    let mut router = axum::Router::new().route("/api/hello", axum::routing::get(|| async { "hi" }));
    if let Some(site) = StaticSite::try_from_args(&cli.static_dir)? {   // `./dist` optional
        router = router.fallback_service(site.into_service());
    }
    let router = Hardening::from_env()?.apply(router);
    let opts = ServeOptions::from_env()?                                 // SHUTDOWN_DRAIN_TIMEOUT
        .health(HealthRoutes::new(HealthChecks::new()))                  // /healthz, /readyz + `serving`
        .telemetry(guard);                                               // flushed after the drain
    let addr = cli.listen.socket_addr();
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|e| StartError::dependency(format!("bind {addr}"), e))?;
    serve_with(listener, router, shutdown_signal(), opts).await?;
    Ok(())
}
```
The same code is the `mbr-server` crate-level doctest, so it compiles in CI. Run
`cargo run -p example-service -- --help` for the flags; `STATIC_DIR=./dist PORT=8080 cargo run -p example-service`.
TLS: enable feature `tls`, pass `--tls-cert/--tls-key` (`TlsArgs`), wrap the listener in
`TlsListener::new(listener, &TlsAcceptorConfig::from_config(&cfg)?)?`, and optionally run
`RedirectListener::bind(addr).await?.redirect_target_port(port).serve(shutdown_signal())` on the
plain port. Tests: `mbr_server::spawn(router)` gives a `ServerHandle` on a loopback port.
