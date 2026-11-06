//! The adapters' only HTTP client: pinned to an allow-list of origins, bounded in time and size.

use std::time::Duration;

use secrecy::{ExposeSecret as _, SecretString};
use serde_json::Value;
use url::Url;

use crate::OAuthError;

/// Per-request timeout.
pub const TIMEOUT: Duration = Duration::from_secs(10);
/// Response body cap.
pub const MAX_BODY_BYTES: usize = 1024 * 1024;

/// A request the client refused or that failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum HttpError {
    /// The URL's origin is not one the adapter was configured with.
    #[error("refusing request to {url}: origin is not the provider's")]
    OriginMismatch {
        /// The refused URL, query stripped.
        url: String,
    },
    /// Connect, TLS, timeout or body read failure.
    #[error("transport: {0}")]
    Transport(#[source] reqwest::Error),
    /// The body exceeded [`MAX_BODY_BYTES`].
    #[error("response body exceeds {MAX_BODY_BYTES} bytes")]
    TooLarge,
    /// A non-2xx answer (redirects are never followed, so 3xx lands here).
    #[error("http status {status}")]
    Status {
        /// The status code.
        status: u16,
        /// The body, capped.
        body: Vec<u8>,
    },
    /// 2xx but not the JSON expected.
    #[error("response is not the expected JSON: {0}")]
    Json(#[source] serde_json::Error),
}

impl HttpError {
    /// The response body as a JSON object's `error` field, if it has one.
    #[must_use]
    pub fn oauth_error(&self) -> Option<String> {
        match self {
            Self::Status { body, .. } => serde_json::from_slice::<Value>(body)
                .ok()
                .and_then(|v| v.get("error")?.as_str().map(str::to_owned)),
            _ => None,
        }
    }

    /// The status when this is [`HttpError::Status`].
    #[must_use]
    pub const fn status(&self) -> Option<u16> {
        match self {
            Self::Status { status, .. } => Some(*status),
            _ => None,
        }
    }

    /// Whether this is a 4xx answer.
    #[must_use]
    pub const fn is_client_error(&self) -> bool {
        matches!(self, Self::Status { status, .. } if *status >= 400 && *status < 500)
    }
}

/// `reqwest` under the adapters' policy: [`TIMEOUT`], no redirects, [`MAX_BODY_BYTES`], a fixed
/// `User-Agent` (GitHub requires one) and a refusal of any URL whose origin is not allow-listed.
#[derive(Clone, Debug)]
pub struct OAuthClient {
    client: reqwest::Client,
    origins: Vec<url::Origin>,
}

impl OAuthClient {
    /// Build a client that only talks to the origins of `allowed`.
    ///
    /// # Errors
    /// [`OAuthError::Config`] when the client cannot be built.
    pub fn new(allowed: &[&Url]) -> Result<Self, OAuthError> {
        let client = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("mbr-auth-oauth/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| OAuthError::Config(format!("http client: {e}")))?;
        Ok(Self {
            client,
            origins: allowed.iter().map(|u| u.origin()).collect(),
        })
    }

    fn check(&self, url: &Url) -> Result<(), HttpError> {
        if self.origins.contains(&url.origin()) {
            Ok(())
        } else {
            Err(HttpError::OriginMismatch {
                url: without_query(url),
            })
        }
    }

    /// `GET url` with `Authorization: Bearer <token>`, expecting JSON.
    ///
    /// # Errors
    /// See [`HttpError`].
    pub async fn get_json_bearer(
        &self,
        url: &Url,
        token: &SecretString,
    ) -> Result<Value, HttpError> {
        self.check(url)?;
        let res = self
            .client
            .get(url.clone())
            .header("accept", "application/json")
            .bearer_auth(token.expose_secret())
            .send()
            .await
            .map_err(HttpError::Transport)?;
        let body = Self::body(res).await?;
        serde_json::from_slice(&body).map_err(HttpError::Json)
    }

    /// `POST url` with a form body and optional HTTP Basic client credentials, expecting JSON.
    ///
    /// # Errors
    /// See [`HttpError`].
    pub async fn post_form_json(
        &self,
        url: &Url,
        params: &[(&str, &str)],
        basic: Option<(&str, &SecretString)>,
    ) -> Result<Value, HttpError> {
        self.check(url)?;
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(params)
            .finish();
        let mut req = self
            .client
            .post(url.clone())
            .header("accept", "application/json")
            .header("content-type", "application/x-www-form-urlencoded")
            .body(body);
        if let Some((user, secret)) = basic {
            req = req.basic_auth(user, Some(secret.expose_secret()));
        }
        let res = req.send().await.map_err(HttpError::Transport)?;
        let body = Self::body(res).await?;
        serde_json::from_slice(&body).map_err(HttpError::Json)
    }

    async fn body(res: reqwest::Response) -> Result<Vec<u8>, HttpError> {
        if res
            .content_length()
            .is_some_and(|len| len > MAX_BODY_BYTES as u64)
        {
            return Err(HttpError::TooLarge);
        }
        let status = res.status().as_u16();
        let bytes = res.bytes().await.map_err(HttpError::Transport)?;
        if bytes.len() > MAX_BODY_BYTES {
            return Err(HttpError::TooLarge);
        }
        if (200..300).contains(&status) {
            Ok(bytes.to_vec())
        } else {
            Err(HttpError::Status {
                status,
                body: bytes.to_vec(),
            })
        }
    }
}

fn without_query(url: &Url) -> String {
    let mut u = url.clone();
    u.set_query(None);
    u.set_fragment(None);
    u.into()
}
