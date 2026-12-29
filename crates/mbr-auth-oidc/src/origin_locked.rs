//! The adapter's only HTTP client: pinned to the issuer's origin and any listed ones, bounded in time and size.

use std::path::Path;
use std::time::Duration;

use mbr_auth_jwt::{JwksFetch, JwtError};
use secrecy::{ExposeSecret as _, SecretString};
use serde_json::Value;
use url::Url;

use crate::OidcError;

/// Per-request timeout.
pub const TIMEOUT: Duration = Duration::from_secs(10);
/// Response body cap.
pub const MAX_BODY_BYTES: usize = 1024 * 1024;

/// A request the client refused or that failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum HttpError {
    /// The URL's origin is neither the issuer's nor an allowed one.
    #[error("refusing request to {url}: origin is not the issuer's ({issuer}) or an allowed one")]
    OriginMismatch {
        /// The refused URL, query stripped.
        url: String,
        /// The pinned origin.
        issuer: String,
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
}

/// `reqwest` under the adapter's policy.
///
/// [`TIMEOUT`], no redirects, [`MAX_BODY_BYTES`], optional extra root certificate, and (when
/// locked) a refusal of any URL whose origin is neither the issuer's nor one given to
/// [`Self::allow_origins`].
#[derive(Clone, Debug)]
pub struct OriginLockedClient {
    client: reqwest::Client,
    origin: Option<url::Origin>,
    allowed: Vec<url::Origin>,
    issuer: String,
}

impl OriginLockedClient {
    /// Build for `issuer`. `ca_file` is read now; `locked = false` disables the origin check.
    ///
    /// # Errors
    /// [`OidcError::Config`] when the CA file cannot be read or parsed, or the client cannot be
    /// built.
    pub fn new(issuer: &Url, ca_file: Option<&Path>, locked: bool) -> Result<Self, OidcError> {
        let mut builder = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("mbr-auth-oidc/", env!("CARGO_PKG_VERSION")));
        if let Some(path) = ca_file {
            let pem = std::fs::read(path).map_err(|e| {
                OidcError::Config(format!("cannot read ca_file {}: {e}", path.display()))
            })?;
            let certs = reqwest::Certificate::from_pem_bundle(&pem).map_err(|e| {
                OidcError::Config(format!("ca_file {} is not PEM: {e}", path.display()))
            })?;
            if certs.is_empty() {
                return Err(OidcError::Config(format!(
                    "ca_file {} holds no certificates",
                    path.display()
                )));
            }
            for cert in certs {
                builder = builder.add_root_certificate(cert);
            }
        }
        let client = builder
            .build()
            .map_err(|e| OidcError::Config(format!("http client: {e}")))?;
        Ok(Self {
            client,
            origin: locked.then(|| issuer.origin()),
            allowed: Vec::new(),
            issuer: issuer.origin().ascii_serialization(),
        })
    }

    /// Also accept these origins while locked.
    #[must_use]
    pub fn allow_origins(mut self, origins: impl IntoIterator<Item = url::Origin>) -> Self {
        self.allowed.extend(origins);
        self
    }

    /// Whether requests are pinned to the issuer's and the allowed origins.
    #[must_use]
    pub const fn is_locked(&self) -> bool {
        self.origin.is_some()
    }

    fn check(&self, url: &Url) -> Result<(), HttpError> {
        let target = url.origin();
        match &self.origin {
            Some(origin) if *origin != target && !self.allowed.contains(&target) => {
                Err(HttpError::OriginMismatch {
                    url: without_query(url),
                    issuer: self.issuer.clone(),
                })
            }
            _ => Ok(()),
        }
    }

    /// `GET url`, expecting JSON.
    ///
    /// # Errors
    /// See [`HttpError`].
    pub async fn get_json(&self, url: &Url) -> Result<Value, HttpError> {
        let body = self.get(url, None).await?;
        serde_json::from_slice(&body).map_err(HttpError::Json)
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
        let body = self.get(url, Some(token)).await?;
        serde_json::from_slice(&body).map_err(HttpError::Json)
    }

    /// `GET url`, returning the raw body of a 2xx.
    ///
    /// # Errors
    /// See [`HttpError`].
    pub async fn get(
        &self,
        url: &Url,
        bearer: Option<&SecretString>,
    ) -> Result<Vec<u8>, HttpError> {
        self.check(url)?;
        let mut req = self
            .client
            .get(url.clone())
            .header("accept", "application/json");
        if let Some(token) = bearer {
            req = req.bearer_auth(token.expose_secret());
        }
        let res = req.send().await.map_err(HttpError::Transport)?;
        Self::body(res).await
    }

    /// `POST url` with a form body and optional HTTP Basic client credentials, returning the raw
    /// body of a 2xx.
    ///
    /// # Errors
    /// See [`HttpError`].
    pub async fn post_form(
        &self,
        url: &Url,
        params: &[(&str, &str)],
        basic: Option<(&str, &SecretString)>,
    ) -> Result<Vec<u8>, HttpError> {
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
        Self::body(res).await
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

impl JwksFetch for OriginLockedClient {
    async fn fetch(&self, url: &Url) -> Result<Vec<u8>, JwtError> {
        self.get(url, None)
            .await
            .map_err(JwtError::jwks_unavailable)
    }
}
