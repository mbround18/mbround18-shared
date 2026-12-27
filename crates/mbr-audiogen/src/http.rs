//! What the HTTP adapters share.

use std::time::Duration;

use bytes::Bytes;

use crate::{AudioError, Result};

/// The largest answer taken from a server: ten minutes of 48 kHz stereo WAV fits.
const MAX_BYTES: usize = 256 * 1024 * 1024;

/// An `http` or `https` address that paths can be joined to.
pub(crate) fn base(address: &str) -> Result<url::Url> {
    let mut base = url::Url::parse(address.trim()).map_err(|_| AudioError::Invalid("base_url"))?;
    if !matches!(base.scheme(), "http" | "https") {
        return Err(AudioError::Invalid("base_url"));
    }
    if !base.path().ends_with('/') {
        let path = format!("{}/", base.path());
        base.set_path(&path);
    }
    Ok(base)
}

pub(crate) fn join(base: &url::Url, path: &str) -> Result<url::Url> {
    base.join(path).map_err(|_| AudioError::Invalid("base_url"))
}

pub(crate) fn client(timeout: Duration) -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(timeout)
        .build()
        .map_err(|_| AudioError::Invalid("http client"))
}

pub(crate) fn transport(error: &reqwest::Error) -> AudioError {
    if error.is_timeout() {
        AudioError::Timeout
    } else {
        AudioError::Unreachable
    }
}

/// Sends `request` and gives a successful answer.
pub(crate) async fn send(request: reqwest::RequestBuilder) -> Result<reqwest::Response> {
    let response = request.send().await.map_err(|e| transport(&e))?;
    let code = response.status();
    if code.is_success() {
        Ok(response)
    } else if code.is_server_error() || matches!(code.as_u16(), 401 | 403 | 404 | 408 | 429) {
        Err(AudioError::Unreachable)
    } else {
        Err(AudioError::BadOutput(format!(
            "the server answered {}",
            code.as_u16()
        )))
    }
}

/// The whole body, up to [`MAX_BYTES`].
pub(crate) async fn body(mut response: reqwest::Response) -> Result<Bytes> {
    let mut all = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| transport(&e))? {
        if all.len() + chunk.len() > MAX_BYTES {
            return Err(AudioError::BadOutput("the answer is too large".to_owned()));
        }
        all.extend_from_slice(&chunk);
    }
    Ok(all.into())
}

/// The body as JSON.
#[cfg(any(feature = "ace-step", feature = "speech-api"))]
pub(crate) async fn json<T: serde::de::DeserializeOwned>(response: reqwest::Response) -> Result<T> {
    serde_json::from_slice(&body(response).await?)
        .map_err(|_| AudioError::BadOutput("the answer isn't the JSON expected".to_owned()))
}
