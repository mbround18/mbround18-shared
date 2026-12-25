//! `playground`: serves the page and runs its pipelines.

use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use clap::Parser;
use mbr_audiogen::{AceStep, QwenTts, SpeechApi};
use mbr_config::StartError;
use mbr_config::args::StaticDirArgs;
use mbr_health::HealthChecks;
use mbr_imagegen::{DynImageGenerator, SdServer};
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
    /// An `sd-server` from stable-diffusion.cpp, for pictures that keep a cast and places the same.
    #[arg(
        long,
        env = "PLAYGROUND_IMAGE_URL",
        default_value = "http://127.0.0.1:8086"
    )]
    image_url: String,
    /// The model it runs, as the page names it.
    #[arg(
        long,
        env = "PLAYGROUND_IMAGE_MODEL",
        default_value = "FLUX.2 klein 4B"
    )]
    image_model: String,
    /// An `ace-server` from acestep.cpp, for music.
    #[arg(
        long,
        env = "PLAYGROUND_MUSIC_URL",
        default_value = "http://127.0.0.1:8085"
    )]
    music_url: String,
    /// A server with the `OpenAI` speech API, for the narrator.
    #[arg(
        long,
        env = "PLAYGROUND_VOICE_URL",
        default_value = "http://127.0.0.1:8880/v1"
    )]
    voice_url: String,
    /// The narrator's model.
    #[arg(long, env = "PLAYGROUND_VOICE_MODEL", default_value = "kokoro")]
    voice_model: String,
    /// The narrator's usual voice.
    #[arg(long, env = "PLAYGROUND_VOICE", default_value = "bm_george")]
    voice: String,
    /// A `tts-server` from qwentts.cpp with the `VoiceDesign` model, which makes up voices.
    #[arg(
        long,
        env = "PLAYGROUND_VOICE_DESIGN_URL",
        default_value = "http://127.0.0.1:8087"
    )]
    voice_design_url: String,
    /// Another with the `Base` model, which reads in them.
    #[arg(
        long,
        env = "PLAYGROUND_VOICE_READ_URL",
        default_value = "http://127.0.0.1:8088"
    )]
    voice_read_url: String,
    /// Use sample pictures, clips and sounds even in a `gpu` build.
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
    let mut engines = engines(Arc::new(text), cli.sample);
    if !cli.sample {
        let music = AceStep::builder(&cli.music_url)
            .finish()
            .map_err(|e| StartError::dependency("music server address", e))?;
        let voice = SpeechApi::builder(&cli.voice_url, &cli.voice_model, &cli.voice)
            .finish()
            .map_err(|e| StartError::dependency("speech server address", e))?;
        let maker = QwenTts::builder(&cli.voice_design_url, &cli.voice_read_url)
            .finish()
            .map_err(|e| StartError::dependency("voice maker address", e))?;
        let maker = Arc::new(maker);
        let painter = cli
            .image_url
            .parse()
            .map_err(|e| StartError::dependency("image server address", e))?;
        let painter = SdServer::new(painter, &cli.image_model)
            .map_err(|e| StartError::dependency("image server", e))?;
        engines = engines
            .with_sound(Arc::new(music), Arc::new(voice))
            .with_voices(maker.clone(), maker)
            .with_painter(DynImageGenerator::new(painter));
    }
    let runs = Runs::open(cli.runs_dir.clone(), engines)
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
