//! Made sound: instrumental music from a description, and lines read aloud, in preset voices
//! or in ones made from words.
//!
//! [`MusicGenerator`], [`SpeechGenerator`] and [`VoiceDesigner`] are the ports. All are object
//! safe, so an application holds an `Arc<dyn MusicGenerator>`, say, and swaps what is behind it.
//! [`MusicHealth`], [`SpeechHealth`] and [`DesignerHealth`] make them `mbr-health` checks.
//!
//! A [`VoiceDesigner`] makes up a voice from a description. The [`VoiceProfile`] it gives can be
//! saved, and a [`SpeechGenerator`] that supports it reads any line in that voice.
//!
//! Adapters sit behind features, none on by default:
//!
//! - `mem`: `MemMusic` and `MemSpeech` play tones, for tests and local development.
//! - `testkit`: the conformance suites any adapter can run.
//! - `ace-step`: `AceStep` asks an ACE-Step 1.5 server (`acestep.cpp`) for music.
//! - `speech-api`: `SpeechApi` asks any server with the `OpenAI` speech API, such as
//!   Kokoro-FastAPI, to read a line.
//! - `qwen-tts`: `QwenTts` makes voices and reads in them, with two `qwentts.cpp` servers.
//!
//! There is no voice cloning, and there won't be: voices are presets or made from words, never
//! from a recording of a person.
//!
//! Every run is an `audiogen.music`, `audiogen.speech` or `audiogen.voice` span with `audiogen.adapter`,
//! `audiogen.bytes` and `outcome` (`ok` or the error code). Prompts, lines and
//! descriptions are never recorded. The crate initialises no subscriber.
#![forbid(unsafe_code)]

/// The README and `llms.md` examples, compiled as doctests.
#[cfg(all(
    doctest,
    feature = "mem",
    feature = "ace-step",
    feature = "speech-api",
    feature = "qwen-tts"
))]
#[doc = include_str!("../README.md")]
#[doc = include_str!("../llms.md")]
pub struct ReadmeDoctests;

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use mbr_health::{HealthCheck, Status};

mod error;
mod types;
mod voice;

#[cfg(feature = "ace-step")]
mod ace_step;
#[cfg(any(feature = "ace-step", feature = "speech-api", feature = "qwen-tts"))]
mod http;
#[cfg(feature = "mem")]
mod mem;
#[cfg(feature = "qwen-tts")]
mod qwen_tts;
#[cfg(feature = "speech-api")]
mod speech_api;
#[cfg(feature = "testkit")]
pub mod testkit;

#[cfg(feature = "ace-step")]
pub use ace_step::{AceStep, AceStepBuilder};
pub use error::{AudioError, Result};
#[cfg(feature = "mem")]
pub use mem::{MemMusic, MemSpeech};
#[cfg(feature = "qwen-tts")]
pub use qwen_tts::{QwenTts, QwenTtsBuilder};
#[cfg(feature = "speech-api")]
pub use speech_api::{SpeechApi, SpeechApiBuilder};
pub use tokio_util::sync::CancellationToken;
pub use types::{Audio, AudioFormat, MAX_CHARS, MusicRequest, SECONDS_RANGE, SpeechRequest, Voice};
pub use voice::{MAX_SAMPLE_CHARS, VoiceProfile, VoiceRequest};

/// A boxed future, so the ports can be trait objects.
pub type AudioFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Makes instrumental music.
pub trait MusicGenerator: Send + Sync {
    /// The model's name, for provenance.
    fn label(&self) -> String;

    /// Whether the backend answers; [`AudioError::Unreachable`] when it doesn't.
    fn health(&self) -> AudioFuture<'_, Result<()>>;

    /// Makes one piece. Returns [`AudioError::Cancelled`] promptly after `cancel`.
    fn compose(
        &self,
        request: MusicRequest,
        cancel: CancellationToken,
    ) -> AudioFuture<'_, Result<Audio>>;
}

/// Reads lines aloud.
pub trait SpeechGenerator: Send + Sync {
    /// The model's name, for provenance.
    fn label(&self) -> String;

    /// Whether the backend answers; [`AudioError::Unreachable`] when it doesn't.
    fn health(&self) -> AudioFuture<'_, Result<()>>;

    /// The preset voices; [`AudioError::Unsupported`], the default, when they can't be listed.
    fn voices(&self) -> AudioFuture<'_, Result<Vec<String>>> {
        Box::pin(async { Err(AudioError::Unsupported) })
    }

    /// Reads one line. [`AudioError::Unsupported`] when it has no voice of the kind asked for.
    /// Returns [`AudioError::Cancelled`] promptly after `cancel`.
    fn speak(
        &self,
        request: SpeechRequest,
        cancel: CancellationToken,
    ) -> AudioFuture<'_, Result<Audio>>;
}

/// Makes up voices from words.
pub trait VoiceDesigner: Send + Sync {
    /// The model's name, for provenance.
    fn label(&self) -> String;

    /// Whether the backend answers; [`AudioError::Unreachable`] when it doesn't.
    fn health(&self) -> AudioFuture<'_, Result<()>>;

    /// Says the request's line in a voice like its description. Applications call
    /// [`VoiceProfile::design`], which keeps the rest of the request with it. Returns
    /// [`AudioError::Cancelled`] promptly after `cancel`.
    fn sample(
        &self,
        request: VoiceRequest,
        cancel: CancellationToken,
    ) -> AudioFuture<'_, Result<Audio>>;
}

fn status(result: Result<()>) -> Status {
    result.map_or_else(|e| Status::down(e.code()), |()| Status::Up)
}

/// A [`MusicGenerator`] as a health check named `music`.
#[derive(Clone)]
pub struct MusicHealth(pub Arc<dyn MusicGenerator>);

impl HealthCheck for MusicHealth {
    fn name(&self) -> &'static str {
        "music"
    }
    async fn check(&self) -> Status {
        status(self.0.health().await)
    }
}

/// A [`SpeechGenerator`] as a health check named `speech`.
#[derive(Clone)]
pub struct SpeechHealth(pub Arc<dyn SpeechGenerator>);

impl HealthCheck for SpeechHealth {
    fn name(&self) -> &'static str {
        "speech"
    }
    async fn check(&self) -> Status {
        status(self.0.health().await)
    }
}

/// A [`VoiceDesigner`] as a health check named `voices`.
#[derive(Clone)]
pub struct DesignerHealth(pub Arc<dyn VoiceDesigner>);

impl HealthCheck for DesignerHealth {
    fn name(&self) -> &'static str {
        "voices"
    }
    async fn check(&self) -> Status {
        status(self.0.health().await)
    }
}

/// Runs `work` inside `span`, unless `cancel` fires first, and records how it went.
#[cfg(any(
    feature = "mem",
    feature = "ace-step",
    feature = "speech-api",
    feature = "qwen-tts"
))]
async fn traced(
    span: tracing::Span,
    cancel: &CancellationToken,
    work: impl Future<Output = Result<Audio>> + Send,
) -> Result<Audio> {
    use tracing::Instrument as _;
    let result = async {
        tokio::select! {
            biased;
            () = cancel.cancelled() => Err(AudioError::Cancelled),
            result = work => result,
        }
    }
    .instrument(span.clone())
    .await;
    match &result {
        Ok(audio) => {
            span.record("audiogen.bytes", audio.bytes.len());
            span.record("outcome", "ok");
        }
        Err(e) => {
            span.record("outcome", e.code());
        }
    }
    result
}

#[cfg(any(feature = "mem", feature = "ace-step"))]
fn music_span(adapter: &'static str) -> tracing::Span {
    tracing::info_span!(
        "audiogen.music",
        audiogen.adapter = adapter,
        audiogen.bytes = tracing::field::Empty,
        outcome = tracing::field::Empty,
    )
}

#[cfg(any(feature = "mem", feature = "speech-api", feature = "qwen-tts"))]
fn speech_span(adapter: &'static str) -> tracing::Span {
    tracing::info_span!(
        "audiogen.speech",
        audiogen.adapter = adapter,
        audiogen.bytes = tracing::field::Empty,
        outcome = tracing::field::Empty,
    )
}

#[cfg(any(feature = "mem", feature = "qwen-tts"))]
fn voice_span(adapter: &'static str) -> tracing::Span {
    tracing::info_span!(
        "audiogen.voice",
        audiogen.adapter = adapter,
        audiogen.bytes = tracing::field::Empty,
        outcome = tracing::field::Empty,
    )
}
