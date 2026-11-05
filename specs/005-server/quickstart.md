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
#[tokio::main]
async fn main() -> Result<(), mbr_config::StartError> {
    let cli = Cli::parse();                                   // flattens ListenArgs, StaticDirArgs, OtelArgs
    let guard = mbr_telemetry::init(cli.otel.into());
    let mut router = axum::Router::new().route("/api/hello", axum::routing::get(|| async { "hi" }));
    if let Some(site) = mbr_spa::StaticSite::try_from_args(&cli.static_dir)? { router = router.fallback_service(site.into_service()); }
    let router = mbr_server_layers::Hardening::from_env()?.apply(router);
    let opts = mbr_server::ServeOptions::from_lookup(&mbr_config::Env)?
        .health(mbr_server::HealthRoutes::new(mbr_health::HealthChecks::new().finish()))
        .telemetry(guard);
    let listener = tokio::net::TcpListener::bind(cli.listen.socket_addr()).await.map_err(mbr_config::StartError::bind)?;
    mbr_server::serve_with(listener, router, mbr_server::shutdown_signal(), opts).await?;
    Ok(())
}
```
Run `cargo run -p example-service -- --help` for the flags; `STATIC_DIR=./dist PORT=8080 cargo run -p example-service`. TLS: enable feature `tls`, pass `--tls-cert/--tls-key`, wrap the listener in `TlsListener::new(listener, TlsAcceptorConfig::from_config(&cfg)?)?`.
