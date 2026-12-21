//! The HTTP client: redirects followed by hand, so the token only ever goes to the
//! endpoint's host (R4, R10).

use std::fmt;
use std::time::Duration;

use reqwest::{Response, StatusCode, header};
use secrecy::{ExposeSecret, SecretString};
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::error::{ModelsError, Result};
use crate::layout::{Env, Folders};

const MAX_HOPS: usize = 5;
const DEFAULT_ENDPOINT: &str = "https://huggingface.co";

/// Network settings gathered by the builder.
#[derive(Default)]
pub(crate) struct NetSettings {
    pub(crate) endpoint: Option<String>,
    pub(crate) token: TokenChoice,
}

#[derive(Default)]
pub(crate) enum TokenChoice {
    /// `HF_TOKEN`, `HF_TOKEN_PATH`, `$HF_HOME/token`, `HUGGING_FACE_HUB_TOKEN`.
    #[default]
    FromEnv,
    None,
    Given(SecretString),
}

pub(crate) struct Http {
    client: reqwest::Client,
    endpoint: Url,
    token: Option<SecretString>,
}

impl fmt::Debug for Http {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Http")
            .field("endpoint", &self.endpoint.origin().ascii_serialization())
            .field("token", &self.token.as_ref().map(|_| "[redacted]"))
            .finish_non_exhaustive()
    }
}

fn read_token(env: &dyn Env, folders: &Folders) -> Option<SecretString> {
    let from_file = |p: std::path::PathBuf| {
        std::fs::read_to_string(p)
            .ok()
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())
    };
    env.var("HF_TOKEN")
        .or_else(|| env.var("HF_TOKEN_PATH").and_then(|p| from_file(p.into())))
        .or_else(|| from_file(folders.hf_home.join("token")))
        .or_else(|| env.var("HUGGING_FACE_HUB_TOKEN"))
        .map(SecretString::from)
}

/// `https`, or `http` to this machine (tests and local mirrors).
fn allowed(url: &Url) -> bool {
    match url.scheme() {
        "https" => true,
        "http" => {
            matches!(
                url.host(),
                Some(url::Host::Ipv4(ip)) if ip.is_loopback()
            ) || matches!(url.host(), Some(url::Host::Ipv6(ip)) if ip.is_loopback())
                || url.host_str() == Some("localhost")
        }
        _ => false,
    }
}

impl Http {
    pub(crate) fn new(net: NetSettings, env: &dyn Env, folders: &Folders) -> Result<Self> {
        let raw = net
            .endpoint
            .or_else(|| env.var("HF_ENDPOINT"))
            .unwrap_or_else(|| DEFAULT_ENDPOINT.to_owned());
        let bad = |reason: &str| ModelsError::Unreachable {
            what: "endpoint".into(),
            reason: reason.into(),
        };
        let endpoint = Url::parse(raw.trim_end_matches('/')).map_err(|_| bad("not a URL"))?;
        if !allowed(&endpoint) {
            return Err(bad("must be https (http only to this machine)"));
        }
        let token = match net.token {
            TokenChoice::FromEnv => read_token(env, folders),
            TokenChoice::None => None,
            TokenChoice::Given(t) => Some(t),
        };
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(30))
            .read_timeout(Duration::from_secs(120))
            .user_agent(concat!("mbr-models/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|_| bad("could not build an HTTP client"))?;
        Ok(Self {
            client,
            endpoint,
            token,
        })
    }

    /// `{endpoint}/{segments...}`, each segment percent-encoded.
    pub(crate) fn url<'a>(&self, segments: impl IntoIterator<Item = &'a str>) -> Url {
        let mut url = self.endpoint.clone();
        if let Ok(mut segs) = url.path_segments_mut() {
            segs.pop_if_empty().extend(segments);
        }
        url
    }

    /// The resolve URL of a file at a revision.
    pub(crate) fn resolve_url(&self, repo: &str, revision: &str, path: &str) -> Url {
        self.url(
            repo.split('/')
                .chain(["resolve", revision])
                .chain(path.split('/')),
        )
    }

    fn same_origin(&self, url: &Url) -> bool {
        url.origin() == self.endpoint.origin()
    }

    /// GET with redirects followed by hand: up to five hops, each `https` (or loopback),
    /// the token only while on the endpoint's origin. `range_from > 0` asks for the tail.
    /// Returns 2xx and 416 responses; maps the rest to errors naming `what`.
    pub(crate) async fn get(
        &self,
        mut url: Url,
        range_from: u64,
        what: &str,
        cancel: &CancellationToken,
    ) -> Result<Response> {
        let unreachable = |reason: String| ModelsError::Unreachable {
            what: what.to_owned(),
            reason,
        };
        for _ in 0..=MAX_HOPS {
            if !allowed(&url) {
                return Err(unreachable("refused a redirect to plain http".into()));
            }
            let mut req = self.client.get(url.clone());
            if let (true, Some(t)) = (self.same_origin(&url), &self.token) {
                req = req.bearer_auth(t.expose_secret());
            }
            if range_from > 0 {
                req = req.header(header::RANGE, format!("bytes={range_from}-"));
            }
            let resp = tokio::select! {
                biased;
                () = cancel.cancelled() => return Err(ModelsError::Cancelled),
                r = req.send() => r.map_err(|e| unreachable(transport(&e)))?,
            };
            let status = resp.status();
            if status.is_redirection() {
                let next = resp
                    .headers()
                    .get(header::LOCATION)
                    .and_then(|l| l.to_str().ok())
                    .and_then(|l| url.join(l).ok())
                    .ok_or_else(|| {
                        unreachable(format!("HTTP {} with no usable Location", status.as_u16()))
                    })?;
                url = next;
                continue;
            }
            return match status {
                s if s.is_success() || s == StatusCode::RANGE_NOT_SATISFIABLE => Ok(resp),
                StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Err(ModelsError::Forbidden {
                    what: what.to_owned(),
                }),
                StatusCode::NOT_FOUND => Err(ModelsError::NotFound {
                    what: what.to_owned(),
                }),
                s => Err(unreachable(format!("HTTP {}", s.as_u16()))),
            };
        }
        Err(unreachable("too many redirects".into()))
    }

    /// GET a JSON document from the endpoint (no range), with its `Link` next page if any.
    pub(crate) async fn get_json(
        &self,
        url: Url,
        what: &str,
        cancel: &CancellationToken,
    ) -> Result<(serde_json::Value, Option<Url>)> {
        let resp = self.get(url, 0, what, cancel).await?;
        let next = resp
            .headers()
            .get(header::LINK)
            .and_then(|l| l.to_str().ok())
            .and_then(next_link);
        let body = resp.bytes().await.map_err(|e| ModelsError::Unreachable {
            what: what.to_owned(),
            reason: transport(&e),
        })?;
        let json = serde_json::from_slice(&body).map_err(|_| ModelsError::Unreachable {
            what: what.to_owned(),
            reason: "the answer is not JSON".into(),
        })?;
        Ok((json, next))
    }
}

/// `<https://…>; rel="next"` from a `Link` header.
fn next_link(link: &str) -> Option<Url> {
    link.split(',').find_map(|part| {
        let (target, params) = part.split_once(';')?;
        params
            .contains("rel=\"next\"")
            .then(|| Url::parse(target.trim().trim_start_matches('<').trim_end_matches('>')).ok())?
    })
}

/// A transport failure, without the URL reqwest would print.
pub(crate) fn transport(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        "timed out".into()
    } else if e.is_connect() {
        "could not connect".into()
    } else if e.is_body() || e.is_decode() {
        "the connection broke mid-answer".into()
    } else {
        "request failed".into()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn schemes() {
        assert!(allowed(&Url::parse("https://cdn.example/x").unwrap()));
        assert!(allowed(&Url::parse("http://127.0.0.1:9/x").unwrap()));
        assert!(allowed(&Url::parse("http://localhost/x").unwrap()));
        assert!(!allowed(&Url::parse("http://example.com/x").unwrap()));
        assert!(!allowed(&Url::parse("ftp://example.com/x").unwrap()));
    }

    #[test]
    fn link_header() {
        let l = r#"<https://huggingface.co/api/models/a/b/tree/x?cursor=abc>; rel="next""#;
        assert_eq!(next_link(l).unwrap().query(), Some("cursor=abc"));
        assert!(next_link(r#"<https://x/>; rel="prev""#).is_none());
    }
}
