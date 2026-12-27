//! `ResendMailer`: one JSON POST to `{base_url}/emails` per message.

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use mbr_health::{HealthCheck, Status};
use reqwest::{StatusCode, Url};
use secrecy::{ExposeSecret, SecretString};
use serde::Serialize;

use crate::{
    MailError, Mailbox, Mailer, Message, Result, install_crypto_provider, is_loopback, traced,
};

/// The production Resend API.
pub const RESEND_BASE_URL: &str = "https://api.resend.com";

/// Default request timeout.
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);

/// Settings for [`ResendMailer`]. `Debug` redacts the key.
#[derive(Clone)]
pub struct ResendConfig {
    api_key: SecretString,
    from: Mailbox,
    reply_to: Option<Mailbox>,
    base_url: String,
    timeout: Duration,
}

impl ResendConfig {
    /// Send as `from` with `api_key`, against [`RESEND_BASE_URL`] with a 10 s timeout.
    #[must_use]
    pub fn new(api_key: SecretString, from: Mailbox) -> Self {
        Self {
            api_key,
            from,
            reply_to: None,
            base_url: RESEND_BASE_URL.to_owned(),
            timeout: DEFAULT_TIMEOUT,
        }
    }

    /// Point at another API root (tests use a wiremock server). `https://` is required except
    /// to loopback.
    #[must_use]
    pub fn base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into();
        self
    }

    /// Set a `reply_to` mailbox on every message that doesn't name its own.
    #[must_use]
    pub fn reply_to(mut self, reply_to: Mailbox) -> Self {
        self.reply_to = Some(reply_to);
        self
    }

    /// Per-request timeout.
    #[must_use]
    pub const fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
}

impl fmt::Debug for ResendConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResendConfig")
            .field("api_key", &"[REDACTED]")
            .field("from", &self.from)
            .field("reply_to", &self.reply_to)
            .field("base_url", &self.base_url)
            .field("timeout", &self.timeout)
            .finish()
    }
}

/// A [`Mailer`] over the Resend HTTP API. Cheap to clone; clones share one HTTP client.
#[derive(Clone)]
pub struct ResendMailer {
    client: reqwest::Client,
    endpoint: Url,
    api_key: SecretString,
    from: String,
    reply_to: Option<String>,
}

impl fmt::Debug for ResendMailer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResendMailer")
            .field("endpoint", &self.endpoint.as_str())
            .finish_non_exhaustive()
    }
}

#[derive(Serialize)]
struct Body<'a> {
    from: String,
    to: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    cc: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    bcc: Vec<String>,
    subject: &'a str,
    text: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    html: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reply_to: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    headers: BTreeMap<&'a str, String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    attachments: Vec<File<'a>>,
}

#[derive(Serialize)]
struct File<'a> {
    filename: &'a str,
    content: String,
    content_type: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    content_id: Option<&'a str>,
}

fn addresses(mailboxes: &[Mailbox]) -> Vec<String> {
    mailboxes.iter().map(ToString::to_string).collect()
}

fn headers(message: &Message) -> BTreeMap<&str, String> {
    let mut headers: BTreeMap<&str, String> =
        message.headers().map(|(n, v)| (n, v.to_owned())).collect();
    if let Some(id) = message.in_reply_to() {
        headers.insert("In-Reply-To", id.to_owned());
    }
    if !message.references().is_empty() {
        headers.insert("References", message.references().join(" "));
    }
    headers
}

impl ResendMailer {
    /// Build the client. Nothing is sent until the first message.
    ///
    /// # Errors
    /// [`MailError::Config`] for an empty key, a bad base URL, or plain `http://` off loopback.
    pub fn new(config: ResendConfig) -> Result<Self> {
        if config.api_key.expose_secret().trim().is_empty() {
            return Err(MailError::Config("RESEND_API_KEY is empty".into()));
        }
        let endpoint = Url::parse(&format!("{}/emails", config.base_url.trim_end_matches('/')))
            .map_err(|_| MailError::Config("Resend base URL is not a valid URL".into()))?;
        match endpoint.scheme() {
            "https" => {}
            "http" if is_loopback(endpoint.host_str().unwrap_or_default()) => {}
            _ => {
                return Err(MailError::Config(
                    "Resend base URL must be https:// (http:// only to loopback)".into(),
                ));
            }
        }
        install_crypto_provider();
        let client = reqwest::Client::builder()
            .timeout(config.timeout)
            .user_agent(concat!("mbr-mail/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|_| MailError::Config("cannot build the Resend HTTP client".into()))?;
        Ok(Self {
            client,
            endpoint,
            api_key: config.api_key,
            from: config.from.to_string(),
            reply_to: config.reply_to.as_ref().map(ToString::to_string),
        })
    }

    async fn post(&self, message: &Message) -> Result<()> {
        let body = Body {
            from: message
                .from()
                .map_or_else(|| self.from.clone(), ToString::to_string),
            to: addresses(message.to()),
            cc: addresses(message.cc()),
            bcc: addresses(message.bcc()),
            subject: message.subject(),
            text: message.text(),
            html: message.html(),
            reply_to: message
                .reply_to()
                .map(ToString::to_string)
                .or_else(|| self.reply_to.clone()),
            headers: headers(message),
            attachments: message
                .attachments()
                .iter()
                .map(|a| File {
                    filename: a.filename(),
                    content: STANDARD.encode(a.content()),
                    content_type: a.content_type(),
                    content_id: a.content_id(),
                })
                .collect(),
        };
        let response = self
            .client
            .post(self.endpoint.clone())
            .bearer_auth(self.api_key.expose_secret())
            .json(&body)
            .send()
            .await
            .map_err(|e| {
                let what = if e.is_timeout() {
                    "timed out"
                } else if e.is_connect() {
                    "could not connect"
                } else {
                    "request failed"
                };
                MailError::send(true, format!("resend: {what}"))
            })?;
        let status = response.status();
        if status.is_success() {
            return Ok(());
        }
        let name = response
            .json::<serde_json::Value>()
            .await
            .ok()
            .and_then(|v| v.get("name")?.as_str().map(str::to_owned))
            .filter(|n| n.len() <= 64 && n.chars().all(|c| c.is_ascii_lowercase() || c == '_'));
        let retryable = status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error();
        let reason = name.map_or_else(
            || format!("resend: HTTP {}", status.as_u16()),
            |n| format!("resend: HTTP {} ({n})", status.as_u16()),
        );
        Err(MailError::send(retryable, reason))
    }
}

impl Mailer for ResendMailer {
    async fn send(&self, message: Message) -> Result<()> {
        traced("resend", message.recipient_count(), self.post(&message)).await
    }

    fn name(&self) -> &'static str {
        "resend"
    }
}

impl HealthCheck for ResendMailer {
    fn name(&self) -> &'static str {
        "mail"
    }

    /// Configuration only: the client was built, so the mailer is `Up`. Resend has no free
    /// probe endpoint and an outage should not take pods out of rotation.
    fn check(&self) -> impl std::future::Future<Output = Status> + Send {
        std::future::ready(Status::Up)
    }
}
