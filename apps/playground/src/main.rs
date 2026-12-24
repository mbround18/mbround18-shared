//! `playground`: serves the page and runs its pipelines.

use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use clap::Parser;
use mbr_config::StartError;
use mbr_config::args::StaticDirArgs;
use mbr_health::HealthChecks;
use mbr_server::{HealthRoutes, ServeOptions, serve_with, shutdown_signal};
use mbr_spa::StaticSite;
use mbr_svggen::LanguageModel;
use mbr_svggen::author::ChatCompletions;
use mbr_telemetry::TelemetryConfig;
use playground::engines::Engines;
use playground::routes;
use playground::runs::Runs;

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// Address to listen on. There is no sign-in: anyone who can reach it can use it.
    #[arg(long, env = "HOST", default_value_t = IpAddr::V4(Ipv4Addr::LOCALHOST))]
    host: IpAddr,
    /// Port to listen on.
    #[arg(long, env = "PORT", default_value_t = 8090)]
    port: u16,
    #[command(flatten)]
    static_dir: StaticDirArgs,
    /// Folder that keeps every run.
    #[arg(long, env = "PLAYGROUND_DIR", default_value = "playground-runs")]
    runs_dir: PathBuf,
    /// A chat-completions server on this machine or network (llama.cpp, Ollama, vLLM).
    #[arg(
        long,
        env = "PLAYGROUND_TEXT_URL",
        default_value = "http://127.0.0.1:11435/v1"
    )]
    text_url: String,
    /// Its model. Drawn vectors need one that can see pictures.
    #[arg(long, env = "PLAYGROUND_TEXT_MODEL", default_value = "gemma3:12b")]
    text_model: String,
    /// Use sample pictures and clips even in a `gpu` build.
    #[arg(long, env = "PLAYGROUND_SAMPLE")]
    sample: bool,
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let config = TelemetryConfig::from_env("PLAYGROUND")
        .into_builder()
        .service_name(env!("CARGO_PKG_NAME"))
        .service_version(env!("CARGO_PKG_VERSION"))
        .finish();
    let guard = mbr_telemetry::init(config);
    match run(cli, guard).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("playground: {e}");
            ExitCode::FAILURE
        }
    }
}

fn engines(text: Arc<dyn LanguageModel>, sample: bool) -> Engines {
    #[cfg(feature = "gpu")]
    if !sample {
        return Engines::local(text);
    }
    if !sample {
        tracing::warn!("built without `gpu`: pictures and clips are samples");
    }
    Engines::sample(text)
}

async fn run(cli: Cli, guard: mbr_telemetry::Guard) -> Result<(), StartError> {
    let text = ChatCompletions::builder(&cli.text_url, &cli.text_model)
        .timeout(Duration::from_secs(300))
        .finish()
        .map_err(|e| StartError::dependency("language model address", e))?;
    let runs = Runs::open(cli.runs_dir.clone(), engines(Arc::new(text), cli.sample))
        .await
        .map_err(|e| StartError::dependency(format!("runs in {}", cli.runs_dir.display()), e))?;

    let mut router = routes::router(runs.clone());
    if let Some(site) = StaticSite::try_from_args(&cli.static_dir)? {
        router = router.fallback_service(site.api_prefixes(["/api/"])?.into_service());
    }
    let router = router.layer(mbr_telemetry::axum::trace_layer().finish());

    let address = (cli.host, cli.port);
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .map_err(|e| StartError::dependency(format!("bind {}:{}", cli.host, cli.port), e))?;
    println!("playground: http://{}:{}", cli.host, cli.port);
    let options = ServeOptions::from_env()?
        .health(HealthRoutes::new(HealthChecks::new()))
        .telemetry(guard)
        .on_shutdown(move || runs.cancel_all());
    serve_with(listener, router, shutdown_signal(), options).await?;
    Ok(())
}
