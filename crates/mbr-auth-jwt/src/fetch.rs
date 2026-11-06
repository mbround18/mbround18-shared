//! The network seam for JWKS documents.

use std::future::Future;

use url::Url;

use crate::JwtError;

/// Fetch the raw bytes of a JWKS document.
///
/// Implementations own the transport policy: a 10 s timeout, no redirects, and a response cap of
/// [`crate::MAX_JWKS_BYTES`] (the cache re-checks the size either way).
pub trait JwksFetch: Send + Sync + 'static {
    /// `GET url`, returning the body on any 2xx.
    ///
    /// # Errors
    /// [`JwtError::JwksUnavailable`] on transport failure, non-2xx or an oversized body.
    fn fetch(&self, url: &Url) -> impl Future<Output = Result<Vec<u8>, JwtError>> + Send;
}

/// [`JwksFetch`] over the workspace `reqwest` (feature `reqwest`): 10 s timeout, no redirects,
/// body capped at [`crate::MAX_JWKS_BYTES`].
#[cfg(feature = "reqwest")]
#[derive(Debug, Clone)]
pub struct ReqwestFetch {
    client: reqwest::Client,
}

#[cfg(feature = "reqwest")]
impl ReqwestFetch {
    /// Timeout applied to every fetch.
    pub const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

    /// Build the client.
    ///
    /// # Errors
    /// [`JwtError::Config`] when the TLS backend cannot be initialised.
    pub fn new() -> Result<Self, JwtError> {
        let client = reqwest::Client::builder()
            .timeout(Self::TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| JwtError::Config(format!("jwks http client: {e}")))?;
        Ok(Self { client })
    }

    /// Wrap an existing client; the caller is responsible for its timeout and redirect policy.
    #[must_use]
    pub const fn from_client(client: reqwest::Client) -> Self {
        Self { client }
    }
}

#[cfg(feature = "reqwest")]
impl JwksFetch for ReqwestFetch {
    async fn fetch(&self, url: &Url) -> Result<Vec<u8>, JwtError> {
        let response = self
            .client
            .get(url.clone())
            .send()
            .await
            .map_err(JwtError::jwks_unavailable)?;
        let status = response.status();
        if !status.is_success() {
            return Err(JwtError::JwksUnavailable(
                format!("jwks endpoint answered {status}").into(),
            ));
        }
        if response
            .content_length()
            .is_some_and(|len| len > crate::MAX_JWKS_BYTES as u64)
        {
            return Err(JwtError::JwksUnavailable(
                "jwks document exceeds the size cap".into(),
            ));
        }
        let body = response.bytes().await.map_err(JwtError::jwks_unavailable)?;
        if body.len() > crate::MAX_JWKS_BYTES {
            return Err(JwtError::JwksUnavailable(
                "jwks document exceeds the size cap".into(),
            ));
        }
        Ok(body.to_vec())
    }
}
