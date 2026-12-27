//! A [`SpeechGenerator`] over the `OpenAI` speech API, as local servers speak it.

use std::time::Duration;

use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::json;

use crate::{
    Audio, AudioError, AudioFuture, CancellationToken, Result, SpeechGenerator, SpeechRequest,
    Voice as Speaker, http, speech_span, traced,
};

/// Voices on a server with `POST audio/speech` (Kokoro-FastAPI, for one).
#[derive(Clone)]
pub struct SpeechApi {
    http: reqwest::Client,
    base: url::Url,
    model: String,
    voice: String,
    api_key: Option<SecretString>,
}

impl std::fmt::Debug for SpeechApi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpeechApi")
            .field("model", &self.model)
            .field("voice", &self.voice)
            .field("api_key", &self.api_key.as_ref().map(|_| "[redacted]"))
            .finish_non_exhaustive()
    }
}

/// Builds a [`SpeechApi`].
#[must_use]
pub struct SpeechApiBuilder {
    base_url: String,
    model: String,
    voice: String,
    api_key: Option<SecretString>,
    timeout: Duration,
}

impl SpeechApi {
    /// `model` on the server at `base_url`, the URL `/audio/speech` hangs off
    /// (`http://localhost:8880/v1` for Kokoro-FastAPI), reading in `voice` unless a request
    /// names another.
    pub fn builder(
        base_url: impl Into<String>,
        model: impl Into<String>,
        voice: impl Into<String>,
    ) -> SpeechApiBuilder {
        SpeechApiBuilder {
            base_url: base_url.into(),
            model: model.into(),
            voice: voice.into(),
            api_key: None,
            timeout: Duration::from_mins(5),
        }
    }

    fn authorised(&self, request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match &self.api_key {
            Some(key) => request.bearer_auth(key.expose_secret()),
            None => request,
        }
    }
}

impl SpeechApiBuilder {
    /// A bearer token, for servers that want one. Local servers usually don't.
    pub fn api_key(mut self, key: SecretString) -> Self {
        self.api_key = Some(key);
        self
    }

    /// The timeout of one line (default 5 minutes).
    pub const fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// The generator.
    ///
    /// # Errors
    /// [`AudioError::Invalid`] for a base URL that isn't `http` or `https`, an empty model or
    /// an unusable voice name.
    pub fn finish(self) -> Result<SpeechApi> {
        if self.model.trim().is_empty() {
            return Err(AudioError::Invalid("model"));
        }
        SpeechRequest::new("x").with_voice(&self.voice).validate()?;
        Ok(SpeechApi {
            http: http::client(self.timeout)?,
            base: http::base(&self.base_url)?,
            model: self.model,
            voice: self.voice,
            api_key: self.api_key,
        })
    }
}

#[derive(Deserialize)]
struct Voices {
    voices: Vec<Voice>,
}

/// Servers list voices as names or as objects.
#[derive(Deserialize)]
#[serde(untagged)]
enum Voice {
    Name(String),
    Entry { id: String },
}

impl SpeechGenerator for SpeechApi {
    fn label(&self) -> String {
        self.model.clone()
    }

    fn health(&self) -> AudioFuture<'_, Result<()>> {
        Box::pin(async {
            let url = http::join(&self.base, "models")?;
            http::send(self.authorised(self.http.get(url)))
                .await
                .map(drop)
                .map_err(|_| AudioError::Unreachable)
        })
    }

    fn voices(&self) -> AudioFuture<'_, Result<Vec<String>>> {
        Box::pin(async {
            let url = http::join(&self.base, "audio/voices")?;
            let request = self.authorised(self.http.get(url));
            let response = request.send().await.map_err(|e| http::transport(&e))?;
            // Listing voices isn't part of the API proper.
            if response.status().is_client_error() {
                return Err(AudioError::Unsupported);
            }
            if !response.status().is_success() {
                return Err(AudioError::Unreachable);
            }
            let found: Voices = http::json(response).await?;
            Ok(found
                .voices
                .into_iter()
                .map(|v| match v {
                    Voice::Name(name) => name,
                    Voice::Entry { id } => id,
                })
                .collect())
        })
    }

    fn speak(
        &self,
        request: SpeechRequest,
        cancel: CancellationToken,
    ) -> AudioFuture<'_, Result<Audio>> {
        Box::pin(async move {
            traced(speech_span("speech-api"), &cancel, async {
                request.validate()?;
                let voice = match &request.voice {
                    None => &self.voice,
                    Some(Speaker::Preset(name)) => name,
                    Some(Speaker::Profile(_)) => return Err(AudioError::Unsupported),
                };
                let url = http::join(&self.base, "audio/speech")?;
                let body = json!({
                    "model": self.model,
                    "input": request.text,
                    "voice": voice,
                    "response_format": "wav",
                    // Kokoro-FastAPI streams unless told not to, and a streamed WAV has no
                    // length in its header. Other servers ignore this.
                    "stream": false,
                });
                let response = http::send(self.authorised(self.http.post(url).json(&body))).await?;
                Audio::new(http::body(response).await?, &self.model, None)
            })
            .await
        })
    }
}
