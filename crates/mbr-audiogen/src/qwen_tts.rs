//! Voices made and read by Qwen3-TTS, on `tts-server` from `qwentts.cpp`.

use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use crate::{
    Audio, AudioError, AudioFuture, CancellationToken, Result, SpeechGenerator, SpeechRequest,
    Voice, VoiceDesigner, VoiceProfile, VoiceRequest, http, speech_span, traced, voice_span,
};

const MODEL: &str = "Qwen3-TTS";

/// A [`VoiceDesigner`] and the [`SpeechGenerator`] that reads in its voices.
///
/// Each `tts-server` holds one model, so there are two: one with the `VoiceDesign` model, which
/// makes samples, and one with the `Base` model, which reads lines like a sample. It has no
/// presets: a line without a [`VoiceProfile`] is [`AudioError::Unsupported`].
#[derive(Debug, Clone)]
pub struct QwenTts {
    http: reqwest::Client,
    design: url::Url,
    read: url::Url,
}

/// Builds a [`QwenTts`].
#[derive(Debug, Clone)]
#[must_use]
pub struct QwenTtsBuilder {
    design_url: String,
    read_url: String,
    timeout: Duration,
}

impl QwenTts {
    /// The server with the `VoiceDesign` model at `design_url` and the one with the `Base` model
    /// at `read_url` (`http://localhost:8080`, say).
    pub fn builder(design_url: impl Into<String>, read_url: impl Into<String>) -> QwenTtsBuilder {
        QwenTtsBuilder {
            design_url: design_url.into(),
            read_url: read_url.into(),
            timeout: Duration::from_mins(10),
        }
    }

    async fn healthy(&self, base: &url::Url) -> Result<()> {
        let url = http::join(base, "health")?;
        let answer = http::send(self.http.get(url)).await;
        answer.map(drop).map_err(|_| AudioError::Unreachable)
    }

    async fn say(&self, base: &url::Url, body: &Value, seed: u64) -> Result<Audio> {
        let url = http::join(base, "v1/audio/speech")?;
        let response = http::send(self.http.post(url).json(body)).await?;
        Audio::new(http::body(response).await?, MODEL, Some(seed))
    }

    /// Gives the server the sample, which it forgets when it restarts, and says what it is called.
    async fn teach(&self, profile: &VoiceProfile) -> Result<String> {
        let name = name(profile);
        let url = http::join(&self.read, "v1/audio/voices")?;
        let voice = json!({
            "name": name,
            "ref_text": profile.line(),
            "wav_b64": STANDARD.encode(profile.sample()),
        });
        http::send(self.http.post(url).json(&voice)).await?;
        Ok(name)
    }
}

/// The same for the same voice, so a server holds each one once however many lines it reads.
fn name(profile: &VoiceProfile) -> String {
    let mut hash = Sha256::new();
    hash.update(profile.sample());
    hash.update(profile.line());
    let id = hash.finalize();
    id[..12].iter().fold("mbr-".to_owned(), |mut name, byte| {
        name.push(char::from_digit(u32::from(byte >> 4), 16).unwrap_or('0'));
        name.push(char::from_digit(u32::from(byte & 15), 16).unwrap_or('0'));
        name
    })
}

/// The server reads a signed number, where a negative one means "pick one".
const fn small(seed: u64) -> u64 {
    seed & 0x7fff_ffff
}

impl QwenTtsBuilder {
    /// The timeout of one sample or line (default 10 minutes, as it may run on a CPU).
    pub const fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// The adapter.
    ///
    /// # Errors
    /// [`AudioError::Invalid`] for a URL that isn't `http` or `https`.
    pub fn finish(self) -> Result<QwenTts> {
        Ok(QwenTts {
            http: http::client(self.timeout)?,
            design: http::base(&self.design_url)?,
            read: http::base(&self.read_url)?,
        })
    }
}

impl VoiceDesigner for QwenTts {
    fn label(&self) -> String {
        MODEL.to_owned()
    }

    fn health(&self) -> AudioFuture<'_, Result<()>> {
        Box::pin(self.healthy(&self.design))
    }

    fn sample(
        &self,
        request: VoiceRequest,
        cancel: CancellationToken,
    ) -> AudioFuture<'_, Result<Audio>> {
        Box::pin(async move {
            traced(voice_span("qwen-tts"), &cancel, async {
                request.validate()?;
                let seed = small(request.seed);
                let body = json!({
                    "input": request.line,
                    "instructions": request.description,
                    "language": "English",
                    "response_format": "wav",
                    "seed": seed,
                });
                self.say(&self.design, &body, seed).await
            })
            .await
        })
    }
}

impl SpeechGenerator for QwenTts {
    fn label(&self) -> String {
        MODEL.to_owned()
    }

    fn health(&self) -> AudioFuture<'_, Result<()>> {
        Box::pin(self.healthy(&self.read))
    }

    fn speak(
        &self,
        request: SpeechRequest,
        cancel: CancellationToken,
    ) -> AudioFuture<'_, Result<Audio>> {
        Box::pin(async move {
            traced(speech_span("qwen-tts"), &cancel, async {
                request.validate()?;
                let Some(Voice::Profile(profile)) = &request.voice else {
                    return Err(AudioError::Unsupported);
                };
                let seed = small(request.seed.unwrap_or_else(|| profile.seed()));
                let body = json!({
                    "input": request.text,
                    "voice": self.teach(profile).await?,
                    "language": "English",
                    "response_format": "wav",
                    "seed": seed,
                });
                self.say(&self.read, &body, seed).await
            })
            .await
        })
    }
}
