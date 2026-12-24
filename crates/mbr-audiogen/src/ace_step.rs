//! A [`MusicGenerator`] over `ace-server`, the HTTP server of `acestep.cpp`.
//!
//! A piece takes two jobs: `lm` plans it (tempo, key and the song's outline), then `synth`
//! plays the plan. The server queues jobs and is asked how they are getting on.

use std::time::Duration;

use bytes::Bytes;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    Audio, AudioError, AudioFuture, CancellationToken, MusicGenerator, MusicRequest, Result, http,
    music_span, traced,
};

const MODEL: &str = "ace-step-1.5";

/// Music from an ACE-Step 1.5 server.
#[derive(Debug, Clone)]
pub struct AceStep {
    http: reqwest::Client,
    base: url::Url,
    timeout: Duration,
    poll: Duration,
}

/// Builds an [`AceStep`].
#[derive(Debug, Clone)]
#[must_use]
pub struct AceStepBuilder {
    base_url: String,
    timeout: Duration,
    poll: Duration,
}

impl AceStep {
    /// The server at `base_url` (`http://localhost:8080`).
    pub fn builder(base_url: impl Into<String>) -> AceStepBuilder {
        AceStepBuilder {
            base_url: base_url.into(),
            timeout: Duration::from_mins(20),
            poll: Duration::from_millis(500),
        }
    }
}

impl AceStepBuilder {
    /// The time limit of a whole piece, queueing included (default 20 minutes).
    pub const fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// How often to ask whether a job is done (default twice a second).
    pub const fn poll(mut self, poll: Duration) -> Self {
        self.poll = poll;
        self
    }

    /// The generator.
    ///
    /// # Errors
    /// [`AudioError::Invalid`] for a base URL that isn't `http` or `https`.
    pub fn finish(self) -> Result<AceStep> {
        Ok(AceStep {
            http: http::client(self.timeout)?,
            base: http::base(&self.base_url)?,
            timeout: self.timeout,
            poll: self.poll,
        })
    }
}

#[derive(Deserialize)]
struct Queued {
    id: String,
}

#[derive(Deserialize)]
struct Progress {
    status: String,
}

/// Cancels a job on the server when dropped before it finished: on a cancel, a timeout or an
/// error, so an abandoned piece doesn't keep the graphics card.
struct Job<'a> {
    server: &'a AceStep,
    id: String,
    over: bool,
}

impl Job<'_> {
    fn url(&self, last: &str) -> Result<url::Url> {
        let mut url = http::join(&self.server.base, "job")?;
        url.query_pairs_mut().append_pair("id", &self.id);
        if !last.is_empty() {
            url.query_pairs_mut().append_pair(last, "1");
        }
        Ok(url)
    }

    async fn result(mut self) -> Result<reqwest::Response> {
        let url = self.url("")?;
        loop {
            let progress: Progress =
                http::json(http::send(self.server.http.get(url.clone())).await?).await?;
            match progress.status.as_str() {
                "running" => tokio::time::sleep(self.server.poll).await,
                "done" => break,
                // The server says why in its log only.
                _ => {
                    self.over = true;
                    return Err(AudioError::BadOutput("the music server failed".to_owned()));
                }
            }
        }
        self.over = true;
        http::send(self.server.http.get(self.url("result")?)).await
    }
}

impl Drop for Job<'_> {
    fn drop(&mut self) {
        if self.over {
            return;
        }
        if let (Ok(url), Ok(runtime)) = (self.url("cancel"), tokio::runtime::Handle::try_current())
        {
            let request = self
                .server
                .http
                .post(url)
                .timeout(Duration::from_secs(5))
                .send();
            runtime.spawn(async move {
                let _ = request.await;
            });
        }
    }
}

impl AceStep {
    async fn job(&self, path: &str, body: &Value) -> Result<reqwest::Response> {
        let url = http::join(&self.base, path)?;
        let queued: Queued = http::json(http::send(self.http.post(url).json(body)).await?).await?;
        Job {
            server: self,
            id: queued.id,
            over: false,
        }
        .result()
        .await
    }

    async fn piece(&self, request: MusicRequest) -> Result<Audio> {
        request.validate()?;
        // The server's seed is a signed 64-bit number where a negative one means random.
        let seed = request.seed.map(|s| s & 0x7fff_ffff);
        let ask = json!({
            "caption": request.prompt,
            "lyrics": "[Instrumental]",
            "duration": request.seconds,
            "seed": seed.map_or_else(|| json!(-1), |s| json!(s)),
        });
        let planned: Value = http::json(self.job("lm", &ask).await?).await?;
        let mut plan = match planned {
            Value::Array(mut plans) if !plans.is_empty() => plans.swap_remove(0),
            plan @ Value::Object(_) => plan,
            _ => {
                return Err(AudioError::BadOutput(
                    "the server planned nothing".to_owned(),
                ));
            }
        };
        plan["output_format"] = json!("mp3");
        plan["mp3_bitrate"] = json!(256);
        let played = self.job("synth", &plan).await?;
        let kind = played
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        let body = http::body(played).await?;
        let sound = if kind.starts_with("multipart/") {
            audio_part(&kind, &body)
                .ok_or_else(|| AudioError::BadOutput("no audio in the answer".to_owned()))?
        } else {
            body
        };
        let used = plan.get("seed").and_then(Value::as_u64).or(seed);
        Audio::new(sound, MODEL, used)
    }
}

impl MusicGenerator for AceStep {
    fn label(&self) -> String {
        MODEL.to_owned()
    }

    fn health(&self) -> AudioFuture<'_, Result<()>> {
        Box::pin(async {
            http::send(self.http.get(http::join(&self.base, "health")?))
                .await
                .map(drop)
                .map_err(|_| AudioError::Unreachable)
        })
    }

    fn compose(
        &self,
        request: MusicRequest,
        cancel: CancellationToken,
    ) -> AudioFuture<'_, Result<Audio>> {
        Box::pin(async move {
            traced(music_span("ace-step"), &cancel, async {
                tokio::time::timeout(self.timeout, self.piece(request))
                    .await
                    .unwrap_or(Err(AudioError::Timeout))
            })
            .await
        })
    }
}

fn find(all: &[u8], what: &[u8]) -> Option<usize> {
    all.windows(what.len()).position(|w| w == what)
}

/// The first `audio/*` part of a multipart body.
fn audio_part(content_type: &str, body: &Bytes) -> Option<Bytes> {
    let boundary = content_type
        .split(';')
        .filter_map(|p| p.trim().split_once('='))
        .find(|(name, _)| name.eq_ignore_ascii_case("boundary"))
        .map(|(_, value)| value.trim_matches('"'))
        .filter(|b| !b.is_empty())?;
    let start = format!("--{boundary}\r\n").into_bytes();
    let end = format!("\r\n--{boundary}").into_bytes();
    let mut at = find(body, &start)? + start.len();
    loop {
        let head = find(&body[at..], b"\r\n\r\n")?;
        let headers = String::from_utf8_lossy(&body[at..at + head]).to_ascii_lowercase();
        let from = at + head + 4;
        // The first boundary after the headers ends the part, whatever a length header says.
        let to = from + find(&body[from..], &end)?;
        if headers
            .lines()
            .any(|h| h.starts_with("content-type:") && h[13..].trim().starts_with("audio/"))
        {
            return Some(body.slice(from..to));
        }
        at = to + end.len();
        if !body[at..].starts_with(b"\r\n") {
            return None;
        }
        at += 2;
    }
}
