//! Two MCP servers in one 005 app, bearer required.
//!
//! ```text
//! EXAMPLE_MCP_TOKEN=s3cret cargo run -p mbr-mcp-http --example http-mount -- --host 127.0.0.1 --port 8080
//! ```
//!
//! `EXAMPLE_MCP_TOKEN_FILE=/run/secrets/mcp` works too. Bind to `127.0.0.1` unless a reverse
//! proxy fronts it; behind one, add the external `Host` with `HttpConfig::allowed_hosts`.
//! `/healthz` and `/readyz` come from 005 and need no token.

mod app;

use clap::Parser;
use mbr_config::StartError;
use mbr_config::args::ListenArgs;
use mbr_server::{HealthRoutes, ServeOptions, serve_with, shutdown_signal};

#[derive(Parser)]
struct Cli {
    #[command(flatten)]
    listen: ListenArgs,
}

#[tokio::main]
async fn main() -> Result<(), StartError> {
    let cli = Cli::parse();
    let token = mbr_config::env::secret("EXAMPLE_MCP_TOKEN").map_err(StartError::other)?;
    let router = app::mcp_router(token).map_err(StartError::other)?;
    let addr = cli.listen.socket_addr();
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|e| StartError::dependency(format!("bind {addr}"), e))?;
    let opts = ServeOptions::default().health(HealthRoutes::new(mbr_health::HealthChecks::new()));
    serve_with(listener, router, shutdown_signal(), opts).await?;
    Ok(())
}
