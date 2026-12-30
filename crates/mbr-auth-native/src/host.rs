//! The only HTTP client: metadata, registration and tokens.

use std::time::Duration;

use reqwest::{RequestBuilder, StatusCode};
use secrecy::SecretString;
use serde::Deserialize;
use url::{Host as UrlHost, Url, form_urlencoded};

use crate::error::{NativeAuthError, Result};

/// For each request. The lock on the token file is held for at most two of them.
const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_BODY: usize = 64 * 1024;

#[derive(Clone)]
pub(crate) struct Host {
    origin: Url,
    web: reqwest::Client,
}

#[derive(Deserialize)]
pub(crate) struct Metadata {
    pub issuer: Url,
    pub authorization_endpoint: Url,
    pub token_endpoint: Url,
    pub registration_endpoint: Option<Url>,
}

#[derive(Deserialize)]
pub(crate) struct Tokens {
    pub access_token: SecretString,
    pub refresh_token: Option<SecretString>,
    #[serde(default)]
    pub expires_in: u64,
}

/// An OAuth error answer.
#[derive(Deserialize)]
struct Problem {
    error: String,
}

impl Host {
    pub(crate) fn new(origin: &Url) -> Result<Self> {
        let loopback = match origin.host() {
            Some(UrlHost::Domain(name)) => name == "localhost",
            Some(UrlHost::Ipv4(ip)) => ip.is_loopback(),
            Some(UrlHost::Ipv6(ip)) => ip.is_loopback(),
            None => false,
        };
        if origin.scheme() != "https" && !(origin.scheme() == "http" && loopback) {
            return Err(NativeAuthError::InsecureOrigin);
        }
        // Only the origin: no path, and no password that would end up in a log.
        let origin = Url::parse(&origin.origin().ascii_serialization())
            .map_err(|_| NativeAuthError::InsecureOrigin)?;
        let mut web = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("mbr-auth-native/", env!("CARGO_PKG_VERSION")));
        if loopback {
            web = web.no_proxy();
        }
        let web = web.build().map_err(std::io::Error::other)?;
        Ok(Self { origin, web })
    }

    pub(crate) const fn origin(&self) -> &Url {
        &self.origin
    }

    pub(crate) async fn metadata(&self) -> Result<Metadata> {
        let mut url = self.origin.clone();
        url.set_path("/.well-known/oauth-authorization-server");
        let metadata: Metadata = send(self.web.get(url), "metadata").await?;
        let ours = |url: &Url| url.origin() == self.origin.origin();
        if ours(&metadata.issuer)
            && ours(&metadata.authorization_endpoint)
            && ours(&metadata.token_endpoint)
            && metadata.registration_endpoint.as_ref().is_none_or(ours)
        {
            Ok(metadata)
        } else {
            Err(NativeAuthError::ForeignEndpoint)
        }
    }

    /// Registers a public client and returns its id.
    pub(crate) async fn register(
        &self,
        endpoint: &Url,
        name: &str,
        redirect: &Url,
        scope: &str,
    ) -> Result<String> {
        #[derive(Deserialize)]
        struct Registered {
            client_id: String,
        }
        let body = serde_json::json!({
            "client_name": name,
            "redirect_uris": [redirect],
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "token_endpoint_auth_method": "none",
            "scope": scope,
        });
        let request = self
            .web
            .post(endpoint.clone())
            .header("content-type", "application/json")
            .body(body.to_string());
        Ok(send::<Registered>(request, "registration").await?.client_id)
    }

    pub(crate) async fn tokens(&self, endpoint: &Url, form: &[(&str, &str)]) -> Result<Tokens> {
        let body = form_urlencoded::Serializer::new(String::new())
            .extend_pairs(form)
            .finish();
        let request = self
            .web
            .post(endpoint.clone())
            .header("content-type", "application/x-www-form-urlencoded")
            .body(body);
        send(request, "token").await
    }
}

/// Sends a request and reads the JSON answer. Errors name `what` was asked for and never quote
/// the answer.
async fn send<T: for<'a> Deserialize<'a>>(request: RequestBuilder, what: &str) -> Result<T> {
    let failed = |e: reqwest::Error| {
        let why = if e.is_timeout() {
            "it took too long to answer"
        } else if e.is_connect() {
            "couldn't connect"
        } else {
            "the connection broke"
        };
        NativeAuthError::Unreachable(why.into())
    };
    let mut answer = request
        .header("accept", "application/json")
        .send()
        .await
        .map_err(failed)?;
    let status = answer.status();
    if status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
        return Err(NativeAuthError::Unreachable(format!(
            "it answered {}",
            status.as_u16()
        )));
    }
    let mut body = Vec::new();
    while let Some(chunk) = answer.chunk().await.map_err(failed)? {
        body.extend_from_slice(&chunk);
        if body.len() > MAX_BODY {
            return Err(NativeAuthError::Refused(format!(
                "the {what} answer is too long"
            )));
        }
    }
    if status.is_success() {
        return serde_json::from_slice(&body)
            .map_err(|_| NativeAuthError::Refused(format!("the {what} answer can't be read")));
    }
    let code = serde_json::from_slice::<Problem>(&body)
        .ok()
        .and_then(|p| error_code(&p.error));
    Err(NativeAuthError::Refused(code.unwrap_or_else(|| {
        format!("{what} request answered {}", status.as_u16())
    })))
}

/// An OAuth error code such as `invalid_grant`, or nothing if it is some other text.
pub(crate) fn error_code(code: &str) -> Option<String> {
    let plain = |c: char| c.is_ascii_lowercase() || c == '_';
    ((1..=40).contains(&code.len()) && code.chars().all(plain)).then(|| code.to_owned())
}
