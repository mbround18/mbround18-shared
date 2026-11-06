//! A cookie-tracking client over `mbr-testkit-http::oneshot`.

use std::collections::BTreeMap;

use axum::Router;
use axum::body::Body;
use http::header::{COOKIE, SET_COOKIE};
use http::{HeaderMap, HeaderValue, Request, Response};
use mbr_testkit_http::oneshot;

/// Header the CSRF token travels in on state-changing requests.
pub const CSRF_HEADER: &str = "x-csrf-token";

/// Remembers `Set-Cookie` headers between requests and replays them, like a browser tab.
#[derive(Clone, Debug, Default)]
pub struct SessionJar {
    cookies: BTreeMap<String, String>,
}

impl SessionJar {
    /// An empty jar.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Send `req` through `app`, adding the jar's cookies and recording any it sets back.
    pub async fn send(&mut self, app: &Router, mut req: Request<Body>) -> Response<bytes::Bytes> {
        if let Some(cookie) = self.cookie_header() {
            req.headers_mut().insert(COOKIE, cookie);
        }
        let response = oneshot(app, req).await;
        self.absorb(response.headers());
        response
    }

    /// `GET path`.
    ///
    /// # Panics
    /// When `path` is not a valid URI.
    pub async fn get(&mut self, app: &Router, path: &str) -> Response<bytes::Bytes> {
        let req = Request::builder()
            .uri(path)
            .body(Body::empty())
            .unwrap_or_else(|e| panic!("request {path}: {e}"));
        self.send(app, req).await
    }

    /// `POST path` with a JSON body and the CSRF header filled from the jar.
    ///
    /// # Panics
    /// When `path` is not a valid URI or `body` fails to serialise.
    pub async fn post_json<T: serde::Serialize + Sync>(
        &mut self,
        app: &Router,
        path: &str,
        body: &T,
    ) -> Response<bytes::Bytes> {
        let json = serde_json::to_vec(body).unwrap_or_else(|e| panic!("json body: {e}"));
        let mut builder = Request::builder()
            .method(http::Method::POST)
            .uri(path)
            .header(http::header::CONTENT_TYPE, "application/json");
        if let Some(csrf) = self.csrf() {
            builder = builder.header(CSRF_HEADER, csrf);
        }
        let req = builder
            .body(Body::from(json))
            .unwrap_or_else(|e| panic!("request {path}: {e}"));
        self.send(app, req).await
    }

    /// Drive a whole browser login: `GET login_path`, follow the 303 into `issuer` (in-process,
    /// via [`crate::MockIssuer::authorize`]) as `claims`, then `GET` the callback it redirects
    /// to. Returns the callback response; the jar now holds the session and CSRF cookies.
    ///
    /// # Panics
    /// When the login route does not redirect to the issuer, or the issuer does not redirect back.
    #[cfg(feature = "wiremock")]
    pub async fn login(
        &mut self,
        app: &Router,
        issuer: &crate::MockIssuer,
        claims: mbr_auth_core::Claims,
        login_path: &str,
    ) -> Response<bytes::Bytes> {
        issuer.next_login(claims);
        let started = self.get(app, login_path).await;
        let location = started
            .headers()
            .get(http::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_else(|| {
                panic!(
                    "login must redirect to the issuer, got {}",
                    started.status()
                )
            });
        let authorize =
            url::Url::parse(location).unwrap_or_else(|e| panic!("login Location {location}: {e}"));
        assert_eq!(
            authorize.origin(),
            issuer.base_url().origin(),
            "login must redirect to the issuer: {location}"
        );
        let back = issuer.authorize(&authorize);
        let callback = format!(
            "{}{}",
            back.path(),
            back.query().map(|q| format!("?{q}")).unwrap_or_default()
        );
        self.get(app, &callback).await
    }

    /// Record every `Set-Cookie` in `headers` (an empty value or `Max-Age=0` deletes).
    pub fn absorb(&mut self, headers: &HeaderMap) {
        for value in headers.get_all(SET_COOKIE) {
            let Ok(text) = value.to_str() else { continue };
            let mut parts = text.split(';').map(str::trim);
            let Some((name, val)) = parts.next().and_then(|kv| kv.split_once('=')) else {
                continue;
            };
            let deleted = val.is_empty() || parts.any(|a| a.eq_ignore_ascii_case("max-age=0"));
            if deleted {
                self.cookies.remove(name);
            } else {
                self.cookies.insert(name.to_owned(), val.to_owned());
            }
        }
    }

    /// A stored cookie value.
    #[must_use]
    pub fn cookie(&self, name: &str) -> Option<&str> {
        self.cookies.get(name).map(String::as_str)
    }

    /// Every stored cookie.
    #[must_use]
    pub const fn cookies(&self) -> &BTreeMap<String, String> {
        &self.cookies
    }

    /// The CSRF token: the value of the `<session>-csrf` cookie, if present.
    #[must_use]
    pub fn csrf(&self) -> Option<String> {
        self.cookies
            .iter()
            .find(|(k, _)| k.ends_with("-csrf"))
            .map(|(_, v)| v.clone())
    }

    /// The `Cookie` header value for the jar's contents.
    #[must_use]
    pub fn cookie_header(&self) -> Option<HeaderValue> {
        if self.cookies.is_empty() {
            return None;
        }
        let joined = self
            .cookies
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ");
        HeaderValue::from_str(&joined).ok()
    }

    /// `Cookie` plus `x-csrf-token` headers for a hand-built request.
    #[must_use]
    pub fn headers(&self) -> HeaderMap {
        let mut h = HeaderMap::new();
        if let Some(c) = self.cookie_header() {
            h.insert(COOKIE, c);
        }
        if let Some(csrf) = self.csrf()
            && let Ok(v) = HeaderValue::from_str(&csrf)
        {
            h.insert(CSRF_HEADER, v);
        }
        h
    }
}
