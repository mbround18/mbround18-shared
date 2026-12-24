//! `ComfyUi`: one picture through `ComfyUI`'s own HTTP API.
//!
//! | Step | Request |
//! |---|---|
//! | health | `GET system_stats` (2 s) |
//! | submit | `POST prompt {"prompt": <filled workflow>, "client_id": <run label>}` |
//! | wait | `GET history/{prompt_id}`, every `poll_min` growing to `poll_max` |
//! | fetch | `GET view?filename=&subfolder=&type=`, streamed under the byte cap |
//! | cancel | `GET queue`, then `POST interrupt` if this run is executing, `POST queue {"delete": [id]}` if it is waiting, nothing otherwise |
//!
//! Every path is resolved against the base address, so a reverse-proxy prefix is kept.
//! Cancelling never touches the person's other work in the same `ComfyUI`.

use std::future::Future;
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use reqwest::header::CONTENT_TYPE;
use serde_json::{Value, json};
use url::Url;

use crate::workflow::{Fill, Placeholder, Workflow};
use crate::{
    CancellationToken, GenerateError, GenerateRequest, GeneratedImage, GeneratorInfo,
    ImageGenerator, Result, random_seed, redact, traced, traced_health,
};

const HEALTH_TIMEOUT: Duration = Duration::from_secs(2);
const CANCEL_TIMEOUT: Duration = Duration::from_secs(2);

/// Builds a [`ComfyUi`]. Defaults: poll every 1 s growing to 3 s, connect within 5 s, each
/// request within 120 s.
#[derive(Debug, Clone)]
#[must_use]
pub struct ComfyUiBuilder {
    base: Url,
    workflow: Workflow,
    model_label: String,
    poll: (Duration, Duration),
    timeouts: (Duration, Duration),
}

impl ComfyUiBuilder {
    /// How often history is read while a run is in progress: `min` first, growing by half
    /// each time up to `max`.
    pub fn poll(mut self, min: Duration, max: Duration) -> Self {
        self.poll = (min, max.max(min));
        self
    }

    /// The connect and per-request time limits; passing either is [`GenerateError::Timeout`].
    pub const fn timeouts(mut self, connect: Duration, request: Duration) -> Self {
        self.timeouts = (connect, request);
        self
    }

    /// Builds the adapter.
    ///
    /// # Errors
    /// [`GenerateError::Protocol`] when the address is not `http` or `https`, or the HTTP
    /// client cannot be built.
    pub fn build(self) -> Result<ComfyUi> {
        if !matches!(self.base.scheme(), "http" | "https") {
            return Err(GenerateError::Protocol(
                "the ComfyUI address must be http or https".into(),
            ));
        }
        drop(rustls::crypto::aws_lc_rs::default_provider().install_default());
        let http = reqwest::Client::builder()
            .connect_timeout(self.timeouts.0)
            .timeout(self.timeouts.1)
            .build()
            .map_err(|_| GenerateError::Protocol("could not build an HTTP client".into()))?;
        let mut base = self.base;
        if !base.path().ends_with('/') {
            let path = format!("{}/", base.path());
            base.set_path(&path);
        }
        let host = base.host_str().unwrap_or_default().to_owned();
        Ok(ComfyUi {
            address: base.as_str().trim_end_matches('/').to_owned(),
            host,
            base,
            workflow: self.workflow,
            model_label: self.model_label,
            http,
            poll: self.poll,
            request_timeout: self.timeouts.1,
        })
    }
}

/// An [`ImageGenerator`] over a `ComfyUI`, with one loaded [`Workflow`].
#[derive(Debug, Clone)]
pub struct ComfyUi {
    base: Url,
    address: String,
    host: String,
    workflow: Workflow,
    model_label: String,
    http: reqwest::Client,
    poll: (Duration, Duration),
    request_timeout: Duration,
}

/// Where `ComfyUI` put the result: filename, subfolder, type.
struct Output {
    filename: String,
    subfolder: String,
    kind: String,
}

impl ComfyUi {
    /// Starts a builder for the `ComfyUI` at `base` (e.g. `http://127.0.0.1:8188` or
    /// `https://lan-box/comfy`), running `workflow`, reporting `model_label`.
    pub fn builder(
        base: Url,
        workflow: Workflow,
        model_label: impl Into<String>,
    ) -> ComfyUiBuilder {
        ComfyUiBuilder {
            base,
            workflow,
            model_label: model_label.into(),
            poll: (Duration::from_secs(1), Duration::from_secs(3)),
            timeouts: (Duration::from_secs(5), Duration::from_secs(120)),
        }
    }

    /// [`ComfyUi::builder`] with the defaults.
    ///
    /// # Errors
    /// See [`ComfyUiBuilder::build`].
    pub fn new(base: Url, workflow: Workflow, model_label: impl Into<String>) -> Result<Self> {
        Self::builder(base, workflow, model_label).build()
    }

    fn url(&self, path: &str) -> Result<Url> {
        self.base
            .join(path)
            .map_err(|_| GenerateError::Protocol("bad ComfyUI path".into()))
    }

    /// A free-text reason with the request's text and the address taken out.
    fn clean(&self, reason: &str, req: &GenerateRequest) -> String {
        redact(
            reason,
            &[&req.prompt, &req.negative_prompt, &self.address, &self.host],
        )
    }

    async fn submit(&self, req: &GenerateRequest, seed: u64) -> Result<String> {
        let prompt = self.workflow.fill(&Fill {
            prompt: &req.prompt,
            negative_prompt: &req.negative_prompt,
            seed,
            width: req.width,
            height: req.height,
        });
        let response = self
            .http
            .post(self.url("prompt")?)
            .json(&json!({ "prompt": prompt, "client_id": req.run_label }))
            .send()
            .await
            .map_err(|e| transport(&e))?;
        let status = response.status();
        let body: Value = response.json().await.map_err(|e| {
            if status.is_success() {
                GenerateError::Protocol("ComfyUI's answer to a prompt was not JSON".into())
            } else if e.is_timeout() {
                GenerateError::Timeout
            } else {
                GenerateError::Refused(format!("ComfyUI answered {status}"))
            }
        })?;
        let node_errors = body
            .get("node_errors")
            .and_then(Value::as_object)
            .is_some_and(|m| !m.is_empty());
        if !status.is_success() || node_errors {
            return Err(GenerateError::Refused(
                self.clean(&refusal_reason(&body), req),
            ));
        }
        body.get("prompt_id")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| GenerateError::Protocol("ComfyUI gave no prompt id".into()))
    }

    /// Reads history until the run's output node has an image, it fails, or `cancel`.
    async fn wait(
        &self,
        prompt_id: &str,
        req: &GenerateRequest,
        cancel: &CancellationToken,
    ) -> Result<Output> {
        let (mut pause, max) = self.poll;
        let url = self.url(&format!("history/{prompt_id}"))?;
        loop {
            tokio::select! {
                biased;
                () = cancel.cancelled() => return Err(GenerateError::Cancelled),
                () = tokio::time::sleep(pause) => {}
            }
            pause = (pause + pause / 2).min(max);
            let history: Value = tokio::select! {
                biased;
                () = cancel.cancelled() => return Err(GenerateError::Cancelled),
                history = self.get_json(url.clone()) => history?,
            };
            let Some(run) = history.get(prompt_id) else {
                continue;
            };
            let status = run.get("status");
            if status
                .and_then(|s| s.get("status_str"))
                .and_then(Value::as_str)
                == Some("error")
            {
                let message = execution_error(status.unwrap_or(&Value::Null));
                return Err(if is_out_of_memory(message) {
                    GenerateError::OutOfMemory
                } else {
                    GenerateError::Refused(self.clean(message, req))
                });
            }
            let image = run
                .get("outputs")
                .and_then(|o| o.get(self.workflow.output_node()))
                .and_then(|n| n.get("images"))
                .and_then(|i| i.get(0));
            if let Some(image) = image {
                let field = |name: &str| {
                    image
                        .get(name)
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned()
                };
                let kind = Some(field("type"))
                    .filter(|t| !t.is_empty())
                    .unwrap_or_else(|| "output".into());
                return Ok(Output {
                    filename: field("filename"),
                    subfolder: field("subfolder"),
                    kind,
                });
            }
            let completed = status
                .and_then(|s| s.get("completed"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if completed {
                return Err(GenerateError::BadOutput(
                    "the workflow produced no image".into(),
                ));
            }
        }
    }

    async fn get_json(&self, url: Url) -> Result<Value> {
        self.http
            .get(url)
            .send()
            .await
            .map_err(|e| transport(&e))?
            .json()
            .await
            .map_err(|e| {
                if e.is_timeout() {
                    GenerateError::Timeout
                } else {
                    GenerateError::Protocol("ComfyUI's history was not JSON".into())
                }
            })
    }

    /// Streams the picture, refusing it as soon as it would cross `max_bytes`.
    async fn fetch(&self, output: Output, max_bytes: u64) -> Result<(Bytes, String)> {
        let mut url = self.url("view")?;
        url.query_pairs_mut()
            .append_pair("filename", &output.filename)
            .append_pair("subfolder", &output.subfolder)
            .append_pair("type", &output.kind);
        let mut response = self.http.get(url).send().await.map_err(|e| transport(&e))?;
        if !response.status().is_success() {
            return Err(GenerateError::BadOutput(format!(
                "ComfyUI answered {} for the picture",
                response.status()
            )));
        }
        let content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        if !content_type.starts_with("image/") {
            return Err(GenerateError::BadOutput(
                "ComfyUI's answer is not an image".into(),
            ));
        }
        let too_large =
            || GenerateError::BadOutput("the picture is larger than the byte cap".into());
        if response.content_length().is_some_and(|n| n > max_bytes) {
            return Err(too_large());
        }
        let mut bytes = BytesMut::new();
        while let Some(chunk) = response.chunk().await.map_err(|e| transport(&e))? {
            if (bytes.len() + chunk.len()) as u64 > max_bytes {
                return Err(too_large());
            }
            bytes.extend_from_slice(&chunk);
        }
        if bytes.is_empty() {
            return Err(GenerateError::BadOutput(
                "ComfyUI sent an empty picture".into(),
            ));
        }
        Ok((bytes.freeze(), content_type))
    }

    /// Stops only this run: interrupted if it is the one executing, removed if it is
    /// waiting, left alone if the queue cannot be read or no longer holds it.
    async fn cancel_prompt(&self, prompt_id: &str) {
        let limit = CANCEL_TIMEOUT.min(self.request_timeout);
        let stop = async {
            let Ok(queue_url) = self.url("queue") else {
                return;
            };
            let queue = match self.http.get(queue_url.clone()).timeout(limit).send().await {
                Ok(r) if r.status().is_success() => r.json::<Value>().await.ok(),
                _ => None,
            };
            let Some(queue) = queue else {
                tracing::debug!(name: "imagegen.comfyui.cancel_skipped", reason = "queue unreadable");
                return;
            };
            let holds = |list: &str| {
                queue
                    .get(list)
                    .and_then(Value::as_array)
                    .is_some_and(|items| {
                        items
                            .iter()
                            .any(|item| item.get(1).and_then(Value::as_str) == Some(prompt_id))
                    })
            };
            if holds("queue_running") {
                tracing::debug!(name: "imagegen.comfyui.interrupt", prompt_id = prompt_id);
                if let Ok(url) = self.url("interrupt") {
                    drop(
                        self.http
                            .post(url)
                            .json(&json!({}))
                            .timeout(limit)
                            .send()
                            .await,
                    );
                }
            } else if holds("queue_pending") {
                tracing::debug!(name: "imagegen.comfyui.dequeue", prompt_id = prompt_id);
                drop(
                    self.http
                        .post(queue_url)
                        .json(&json!({ "delete": [prompt_id] }))
                        .timeout(limit)
                        .send()
                        .await,
                );
            } else {
                tracing::debug!(name: "imagegen.comfyui.cancel_skipped", reason = "not queued");
            }
        };
        drop(tokio::time::timeout(limit, stop).await);
    }

    async fn run(&self, req: GenerateRequest, cancel: CancellationToken) -> Result<GeneratedImage> {
        req.validate()?;
        req.refuse_references()?;
        if cancel.is_cancelled() {
            return Err(GenerateError::Cancelled);
        }
        let seed = req.seed.unwrap_or_else(random_seed);
        let prompt_id = self.submit(&req, seed).await?;
        tracing::debug!(name: "imagegen.comfyui.submitted", prompt_id = %prompt_id);
        let output = match self.wait(&prompt_id, &req, &cancel).await {
            Ok(output) => output,
            Err(GenerateError::Cancelled) => {
                self.cancel_prompt(&prompt_id).await;
                return Err(GenerateError::Cancelled);
            }
            Err(e) => return Err(e),
        };
        let (bytes, content_type) = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(GenerateError::Cancelled),
            fetched = self.fetch(output, req.max_bytes) => fetched?,
        };
        Ok(GeneratedImage {
            bytes,
            content_type,
            seed_used: self.workflow.has(Placeholder::Seed).then_some(seed),
        })
    }
}

fn transport(e: &reqwest::Error) -> GenerateError {
    if e.is_timeout() {
        GenerateError::Timeout
    } else if e.is_connect() {
        GenerateError::Unreachable
    } else {
        GenerateError::Protocol("the connection to ComfyUI failed".into())
    }
}

fn is_out_of_memory(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("out of memory") || lower.contains("outofmemory")
}

/// A short reason from a refused prompt's answer: `ComfyUI`'s message and the failing nodes.
fn refusal_reason(body: &Value) -> String {
    let message = body
        .get("error")
        .and_then(|e| e.get("message"))
        .and_then(Value::as_str)
        .unwrap_or("ComfyUI refused the workflow");
    let nodes: Vec<&str> = body
        .get("node_errors")
        .and_then(Value::as_object)
        .map_or_else(Vec::new, |m| m.keys().map(String::as_str).collect());
    if nodes.is_empty() {
        message.to_owned()
    } else {
        format!("{message} (nodes {})", nodes.join(", "))
    }
}

/// The exception message of an errored run.
fn execution_error(status: &Value) -> &str {
    status
        .get("messages")
        .and_then(Value::as_array)
        .and_then(|messages| {
            messages.iter().find_map(|m| {
                (m.get(0).and_then(Value::as_str) == Some("execution_error"))
                    .then(|| m.get(1)?.get("exception_message")?.as_str())
                    .flatten()
            })
        })
        .unwrap_or("the workflow failed")
        .trim()
}

impl ImageGenerator for ComfyUi {
    fn describe(&self) -> GeneratorInfo {
        GeneratorInfo {
            adapter: "comfyui",
            model_label: self.model_label.clone(),
            workflow_fingerprint: Some(self.workflow.fingerprint().to_owned()),
        }
    }

    fn health(&self) -> impl Future<Output = Result<()>> + Send {
        traced_health("comfyui", async {
            let response = self
                .http
                .get(self.url("system_stats")?)
                .timeout(HEALTH_TIMEOUT.min(self.request_timeout))
                .send()
                .await
                .map_err(|_| GenerateError::Unreachable)?;
            if response.status().is_success() {
                Ok(())
            } else {
                Err(GenerateError::Unreachable)
            }
        })
    }

    async fn generate(
        &self,
        req: GenerateRequest,
        cancel: CancellationToken,
    ) -> Result<GeneratedImage> {
        let span_req = req.clone();
        traced("comfyui", &span_req, self.run(req, cancel)).await
    }
}
