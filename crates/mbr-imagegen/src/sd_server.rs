//! `SdServer`: one picture through `sd-server`, the HTTP server of `stable-diffusion.cpp`.
//!
//! | Step | Request |
//! |---|---|
//! | health | `GET sdcpp/v1/capabilities` (2 s) |
//! | submit | `POST sdcpp/v1/img_gen` |
//! | wait and fetch | `GET sdcpp/v1/jobs/{id}`, every `poll`; the finished job holds the picture |
//! | cancel | `POST sdcpp/v1/jobs/{id}/cancel` when the caller cancels, times out or goes away |
//!
//! Every path is resolved against the base address, so a reverse-proxy prefix is kept.

use std::future::Future;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bytes::{Bytes, BytesMut};
use serde_json::{Value, json};
use url::Url;

use crate::{
    CancellationToken, GenerateError, GenerateRequest, GeneratedImage, GeneratorInfo,
    ImageGenerator, Result, random_seed, redact, traced, traced_health,
};

const ADAPTER: &str = "sd-server";
const SHORT: Duration = Duration::from_secs(2);
/// Room for the rest of a job's JSON beside its picture.
const JOB_ROOM: u64 = 64 << 10;

/// Builds an [`SdServer`]. Defaults: 4 steps of `euler` with guidance 1 (what distilled models
/// such as FLUX.2 klein want), a question every 250 ms, 5 s to connect, 10 minutes a picture.
#[derive(Debug, Clone)]
#[must_use]
pub struct SdServerBuilder {
    base: Url,
    model_label: String,
    sampler: String,
    steps: u32,
    guidance: f32,
    poll: Duration,
    timeouts: (Duration, Duration),
}

impl SdServerBuilder {
    /// The sampler, its number of steps and the text guidance.
    pub fn sampling(mut self, sampler: impl Into<String>, steps: u32, guidance: f32) -> Self {
        self.sampler = sampler.into();
        self.steps = steps;
        self.guidance = guidance;
        self
    }

    /// How often to ask whether the picture is done.
    pub const fn poll(mut self, poll: Duration) -> Self {
        self.poll = poll;
        self
    }

    /// The limit to connect, and the limit for a whole picture, queueing included; passing
    /// either is [`GenerateError::Timeout`].
    pub const fn timeouts(mut self, connect: Duration, picture: Duration) -> Self {
        self.timeouts = (connect, picture);
        self
    }

    /// Builds the adapter.
    ///
    /// # Errors
    /// [`GenerateError::Protocol`] when the address is not `http` or `https`, or the HTTP
    /// client cannot be built.
    pub fn build(self) -> Result<SdServer> {
        let mut base = self.base;
        if !matches!(base.scheme(), "http" | "https") {
            return Err(GenerateError::Protocol(
                "the image server's address must be http or https".into(),
            ));
        }
        drop(rustls::crypto::aws_lc_rs::default_provider().install_default());
        let http = reqwest::Client::builder()
            .connect_timeout(self.timeouts.0)
            .timeout(self.timeouts.1)
            .build()
            .map_err(|_| GenerateError::Protocol("could not build an HTTP client".into()))?;
        if !base.path().ends_with('/') {
            let path = format!("{}/", base.path());
            base.set_path(&path);
        }
        Ok(SdServer {
            http,
            base,
            model_label: self.model_label,
            sampler: self.sampler,
            steps: self.steps,
            guidance: self.guidance,
            poll: self.poll,
            limit: self.timeouts.1,
        })
    }
}

/// An [`ImageGenerator`] over a running `sd-server`. It uses the request's reference pictures;
/// the prompt calls them "image 1", "image 2" and so on, in order.
#[derive(Debug, Clone)]
pub struct SdServer {
    http: reqwest::Client,
    base: Url,
    model_label: String,
    sampler: String,
    steps: u32,
    guidance: f32,
    poll: Duration,
    limit: Duration,
}

/// Cancels its job on the server when dropped before it finished: on a cancel, a timeout, an
/// error or an abandoned call.
struct Job<'a> {
    server: &'a SdServer,
    url: Url,
    over: bool,
}

impl Drop for Job<'_> {
    fn drop(&mut self) {
        if self.over {
            return;
        }
        let mut url = self.url.clone();
        if let Ok(mut path) = url.path_segments_mut() {
            path.push("cancel");
        }
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            let request = self.server.http.post(url).timeout(SHORT).send();
            runtime.spawn(async move { drop(request.await) });
        }
    }
}

impl SdServer {
    /// Starts a builder for the server at `base` (e.g. `http://127.0.0.1:1234`), reporting
    /// `model_label`.
    pub fn builder(base: Url, model_label: impl Into<String>) -> SdServerBuilder {
        SdServerBuilder {
            base,
            model_label: model_label.into(),
            sampler: "euler".into(),
            steps: 4,
            guidance: 1.0,
            poll: Duration::from_millis(250),
            timeouts: (Duration::from_secs(5), Duration::from_mins(10)),
        }
    }

    /// [`SdServer::builder`] with the defaults.
    ///
    /// # Errors
    /// See [`SdServerBuilder::build`].
    pub fn new(base: Url, model_label: impl Into<String>) -> Result<Self> {
        Self::builder(base, model_label).build()
    }

    fn url(&self, path: &str) -> Result<Url> {
        self.base
            .join(path)
            .map_err(|_| GenerateError::Protocol("bad image server path".into()))
    }

    /// The server's own reason with the request's text and the address taken out.
    fn reason(&self, body: &Value, req: &GenerateRequest) -> String {
        let error = body.get("error").unwrap_or(&Value::Null);
        let said = error
            .as_str()
            .or_else(|| error.get("message").and_then(Value::as_str))
            .or_else(|| body.get("message").and_then(Value::as_str))
            .unwrap_or("the image server gave no reason");
        let address = self.base.as_str().trim_end_matches('/');
        let host = self.base.host_str().unwrap_or_default();
        redact(said, &[&req.prompt, &req.negative_prompt, address, host])
    }

    async fn submit(&self, req: &GenerateRequest, seed: u64) -> Result<Job<'_>> {
        let references: Vec<String> = req.references.iter().map(|r| STANDARD.encode(r)).collect();
        let body = json!({
            "prompt": req.prompt,
            "negative_prompt": req.negative_prompt,
            "width": req.width,
            "height": req.height,
            "seed": seed,
            "batch_count": 1,
            "ref_images": references,
            "output_format": "png",
            // Otherwise the prompt travels inside the picture.
            "embed_image_metadata": false,
            "sample_params": {
                "sample_method": self.sampler,
                "sample_steps": self.steps,
                "guidance": { "txt_cfg": self.guidance },
            },
        });
        let response = self
            .http
            .post(self.url("sdcpp/v1/img_gen")?)
            .json(&body)
            .send()
            .await
            .map_err(|e| transport(&e))?;
        let status = response.status();
        let answer = json_under(response, JOB_ROOM).await;
        if !status.is_success() {
            let answer = answer.unwrap_or(Value::Null);
            let no_model = answer.get("code").and_then(Value::as_str) == Some("model_not_loaded");
            return Err(match status.as_u16() {
                429 | 503 if !no_model => GenerateError::Busy,
                _ => GenerateError::Refused(self.reason(&answer, req)),
            });
        }
        let answer = answer?;
        let id = answer
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .ok_or_else(|| GenerateError::Protocol("the image server gave no job id".into()))?;
        let mut url = self.url("sdcpp/v1/jobs")?;
        if let Ok(mut path) = url.path_segments_mut() {
            path.push(id);
        }
        Ok(Job {
            server: self,
            url,
            over: false,
        })
    }

    async fn wait(&self, mut job: Job<'_>, req: &GenerateRequest) -> Result<Bytes> {
        // The picture comes as base64 inside the job's JSON.
        let room = (req.max_bytes.saturating_mul(4) / 3).saturating_add(JOB_ROOM);
        loop {
            let response = self
                .http
                .get(job.url.clone())
                .send()
                .await
                .map_err(|e| transport(&e))?;
            if !response.status().is_success() {
                return Err(GenerateError::Protocol(format!(
                    "the image server answered {} for a job",
                    response.status()
                )));
            }
            let body = json_under(response, room).await?;
            match body.get("status").and_then(Value::as_str) {
                Some("queued" | "generating") => tokio::time::sleep(self.poll).await,
                Some("completed") => {
                    job.over = true;
                    return picture(&body, req.max_bytes);
                }
                Some("cancelled") => {
                    job.over = true;
                    return Err(GenerateError::Refused(
                        "the image server cancelled the job".into(),
                    ));
                }
                Some("failed") => {
                    job.over = true;
                    let reason = self.reason(&body, req);
                    return Err(if reason.to_ascii_lowercase().contains("out of memory") {
                        GenerateError::OutOfMemory
                    } else {
                        GenerateError::Refused(reason)
                    });
                }
                _ => {
                    return Err(GenerateError::Protocol(
                        "the image server gave an unknown job status".into(),
                    ));
                }
            }
        }
    }

    async fn run(&self, req: GenerateRequest, cancel: CancellationToken) -> Result<GeneratedImage> {
        req.validate()?;
        if req.references.iter().any(Bytes::is_empty) {
            return Err(GenerateError::Invalid("references"));
        }
        if cancel.is_cancelled() {
            return Err(GenerateError::Cancelled);
        }
        // The server's seed is signed, and a negative one means random.
        let seed = req.seed.unwrap_or_else(random_seed) & i64::MAX.unsigned_abs();
        let made = async {
            let job = self.submit(&req, seed).await?;
            tracing::debug!(name: "imagegen.sd_server.submitted", references = req.references.len());
            self.wait(job, &req).await
        };
        let bytes = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(GenerateError::Cancelled),
            made = tokio::time::timeout(self.limit, made) => made.unwrap_or(Err(GenerateError::Timeout))?,
        };
        Ok(GeneratedImage {
            bytes,
            content_type: "image/png".into(),
            seed_used: Some(seed),
        })
    }
}

fn picture(job: &Value, max_bytes: u64) -> Result<Bytes> {
    let encoded = job
        .pointer("/result/images/0/b64_json")
        .and_then(Value::as_str)
        .ok_or_else(|| GenerateError::BadOutput("the image server made no picture".into()))?;
    let bytes = STANDARD
        .decode(encoded)
        .map_err(|_| GenerateError::BadOutput("the picture was not base64".into()))?;
    if bytes.len() as u64 > max_bytes {
        return Err(too_large());
    }
    if !bytes.starts_with(b"\x89PNG") {
        return Err(GenerateError::BadOutput("the answer is not a PNG".into()));
    }
    Ok(bytes.into())
}

fn too_large() -> GenerateError {
    GenerateError::BadOutput("the picture is larger than the byte cap".into())
}

/// The answer's JSON, given up on as soon as it would cross `room` bytes.
async fn json_under(mut response: reqwest::Response, room: u64) -> Result<Value> {
    let mut body = BytesMut::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| transport(&e))? {
        if (body.len() + chunk.len()) as u64 > room {
            return Err(too_large());
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body)
        .map_err(|_| GenerateError::Protocol("the image server's answer was not JSON".into()))
}

fn transport(e: &reqwest::Error) -> GenerateError {
    if e.is_timeout() {
        GenerateError::Timeout
    } else if e.is_connect() {
        GenerateError::Unreachable
    } else {
        GenerateError::Protocol("the connection to the image server failed".into())
    }
}

impl ImageGenerator for SdServer {
    fn describe(&self) -> GeneratorInfo {
        GeneratorInfo {
            adapter: ADAPTER,
            model_label: self.model_label.clone(),
            workflow_fingerprint: None,
        }
    }

    fn health(&self) -> impl Future<Output = Result<()>> + Send {
        traced_health(ADAPTER, async {
            let answer = self
                .http
                .get(self.url("sdcpp/v1/capabilities")?)
                .timeout(SHORT.min(self.limit))
                .send()
                .await;
            match answer {
                Ok(answer) if answer.status().is_success() => Ok(()),
                _ => Err(GenerateError::Unreachable),
            }
        })
    }

    async fn generate(
        &self,
        req: GenerateRequest,
        cancel: CancellationToken,
    ) -> Result<GeneratedImage> {
        let span_req = req.clone();
        traced(ADAPTER, &span_req, self.run(req, cancel)).await
    }
}
