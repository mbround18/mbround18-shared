//! A [`LanguageModel`] over the chat-completions protocol that local model servers serve
//! (llama.cpp's `llama-server`, Ollama, vLLM, LM Studio). No vendor is assumed: give the
//! server's base URL and the model's name.

use std::time::Duration;

use base64::Engine as _;
use secrecy::{ExposeSecret, SecretString};
use serde_json::{Value, json};

use super::model::{LanguageModel, Message, ModelFuture, Part, Role};
use crate::{CancellationToken, Result, SvgError};

/// The default request timeout: local models on one card can take minutes per answer.
pub(crate) const DEFAULT_TIMEOUT: Duration = Duration::from_secs(600);
/// The default answer length, in tokens.
pub(crate) const DEFAULT_MAX_TOKENS: u32 = 16_000;

/// A model behind a chat-completions server.
#[derive(Clone)]
pub struct ChatCompletions {
    http: reqwest::Client,
    base: url::Url,
    model: String,
    api_key: Option<SecretString>,
    max_tokens: u32,
}

impl std::fmt::Debug for ChatCompletions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatCompletions")
            .field("base", &self.base.as_str())
            .field("model", &self.model)
            .field("api_key", &self.api_key.as_ref().map(|_| "[redacted]"))
            .field("max_tokens", &self.max_tokens)
            .finish_non_exhaustive()
    }
}

impl ChatCompletions {
    /// A model named `model` on the server at `base_url`, the URL that `/chat/completions`
    /// hangs off (`http://localhost:8080/v1` for llama-server, `http://localhost:11434/v1` for
    /// Ollama).
    pub fn builder(
        base_url: impl Into<String>,
        model: impl Into<String>,
    ) -> ChatCompletionsBuilder {
        ChatCompletionsBuilder {
            base_url: base_url.into(),
            model: model.into(),
            api_key: None,
            timeout: DEFAULT_TIMEOUT,
            max_tokens: DEFAULT_MAX_TOKENS,
        }
    }

    fn endpoint(&self, path: &str) -> Result<url::Url> {
        self.base
            .join(path)
            .map_err(|_| SvgError::Invalid("base_url"))
    }

    fn request(&self, builder: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match &self.api_key {
            Some(key) => builder.bearer_auth(key.expose_secret()),
            None => builder,
        }
    }
}

/// Builds a [`ChatCompletions`].
#[must_use]
pub struct ChatCompletionsBuilder {
    base_url: String,
    model: String,
    api_key: Option<SecretString>,
    timeout: Duration,
    max_tokens: u32,
}

impl std::fmt::Debug for ChatCompletionsBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatCompletionsBuilder")
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .finish_non_exhaustive()
    }
}

impl ChatCompletionsBuilder {
    /// A bearer token, for servers that want one. Local servers usually don't.
    pub fn api_key(mut self, key: SecretString) -> Self {
        self.api_key = Some(key);
        self
    }

    /// The timeout of one answer (default 10 minutes).
    pub const fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// The longest answer, in tokens (default 16,000).
    pub const fn max_tokens(mut self, tokens: u32) -> Self {
        self.max_tokens = tokens;
        self
    }

    /// The model.
    ///
    /// # Errors
    /// [`SvgError::Invalid`] for a base URL that isn't `http` or `https`, or an empty model
    /// name.
    pub fn finish(self) -> Result<ChatCompletions> {
        let mut base =
            url::Url::parse(self.base_url.trim()).map_err(|_| SvgError::Invalid("base_url"))?;
        if !matches!(base.scheme(), "http" | "https") {
            return Err(SvgError::Invalid("base_url"));
        }
        if !base.path().ends_with('/') {
            let path = format!("{}/", base.path());
            base.set_path(&path);
        }
        if self.model.trim().is_empty() {
            return Err(SvgError::Invalid("model"));
        }
        let http = reqwest::Client::builder()
            .timeout(self.timeout)
            .build()
            .map_err(|_| SvgError::Invalid("http client"))?;
        Ok(ChatCompletions {
            http,
            base,
            model: self.model,
            api_key: self.api_key,
            max_tokens: self.max_tokens,
        })
    }
}

/// The message in the protocol's shape: plain text content, or parts when there are images.
fn wire(message: &Message) -> Value {
    let role = match message.role {
        Role::System => "system",
        Role::Assistant => "assistant",
        _ => "user",
    };
    if message.pngs().next().is_none() {
        return json!({ "role": role, "content": message.text() });
    }
    let parts: Vec<Value> = message
        .parts
        .iter()
        .map(|part| match part {
            Part::Text(text) => json!({ "type": "text", "text": text }),
            Part::Png(png) => json!({
                "type": "image_url",
                "image_url": {
                    "url": format!(
                        "data:image/png;base64,{}",
                        base64::engine::general_purpose::STANDARD.encode(png)
                    )
                }
            }),
        })
        .collect();
    json!({ "role": role, "content": parts })
}

fn transport(error: &reqwest::Error) -> SvgError {
    if error.is_timeout() {
        SvgError::Timeout
    } else {
        SvgError::Unreachable
    }
}

fn status(code: reqwest::StatusCode) -> SvgError {
    if code.is_server_error() || matches!(code.as_u16(), 401 | 403 | 404 | 408 | 429) {
        SvgError::Unreachable
    } else {
        SvgError::BadOutput(format!("model server answered {}", code.as_u16()))
    }
}

/// The answer's text, or why there is none.
fn answer(body: &Value) -> Result<String> {
    let choice = body
        .get("choices")
        .and_then(|c| c.get(0))
        .ok_or_else(|| SvgError::BadOutput("no choices in the answer".to_owned()))?;
    let content = choice.pointer("/message/content");
    let text = match content {
        Some(Value::String(text)) => text.clone(),
        // Some servers answer in parts too.
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|p| p.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    };
    if text.trim().is_empty() {
        return Err(SvgError::BadOutput("empty answer".to_owned()));
    }
    if choice.get("finish_reason").and_then(Value::as_str) == Some("length") {
        return Err(SvgError::BadOutput("the answer was cut off".to_owned()));
    }
    Ok(text)
}

impl LanguageModel for ChatCompletions {
    fn label(&self) -> String {
        self.model.clone()
    }

    fn health(&self) -> ModelFuture<'_, Result<()>> {
        Box::pin(async move {
            let url = self.endpoint("models")?;
            let response = self
                .request(self.http.get(url))
                .send()
                .await
                .map_err(|e| transport(&e))?;
            if response.status().is_success() {
                Ok(())
            } else {
                Err(SvgError::Unreachable)
            }
        })
    }

    fn complete(
        &self,
        messages: Vec<Message>,
        cancel: CancellationToken,
    ) -> ModelFuture<'_, Result<String>> {
        Box::pin(async move {
            let url = self.endpoint("chat/completions")?;
            let body = json!({
                "model": self.model,
                "max_tokens": self.max_tokens,
                "messages": messages.iter().map(wire).collect::<Vec<_>>(),
            });
            let send = async {
                let response = self
                    .request(self.http.post(url).json(&body))
                    .send()
                    .await
                    .map_err(|e| transport(&e))?;
                if !response.status().is_success() {
                    return Err(status(response.status()));
                }
                let body: Value = response.json().await.map_err(|e| {
                    if e.is_timeout() {
                        SvgError::Timeout
                    } else {
                        SvgError::BadOutput("the answer isn't JSON".to_owned())
                    }
                })?;
                answer(&body)
            };
            tokio::select! {
                biased;
                () = cancel.cancelled() => Err(SvgError::Cancelled),
                result = send => result,
            }
        })
    }
}
