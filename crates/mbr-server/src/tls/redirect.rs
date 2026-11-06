//! [`RedirectListener`]: a plain-HTTP port that answers every request with `308` to HTTPS.

use std::net::SocketAddr;

use axum::Router;
use axum::body::Body;
use axum::extract::Request;
use axum::response::{IntoResponse, Response};
use http::header::{CACHE_CONTROL, CONTENT_TYPE, HOST, LOCATION};
use http::{HeaderValue, StatusCode};
use tokio::net::TcpListener;

use crate::{ServeError, TlsError};

/// Listens on a plain port and redirects everything (probes included) to `https://`.
#[derive(Debug)]
pub struct RedirectListener {
    listener: TcpListener,
    target_port: Option<u16>,
}

impl RedirectListener {
    /// Bind the plain-HTTP port.
    ///
    /// # Errors
    /// [`TlsError::Bind`] when the socket cannot be bound.
    pub async fn bind(addr: SocketAddr) -> Result<Self, TlsError> {
        let listener = TcpListener::bind(addr)
            .await
            .map_err(|source| TlsError::Bind { addr, source })?;
        Ok(Self {
            listener,
            target_port: None,
        })
    }

    /// Add an explicit port to the `Location` (for an HTTPS listener that is not on 443).
    #[must_use]
    pub const fn redirect_target_port(mut self, port: u16) -> Self {
        self.target_port = Some(port);
        self
    }

    /// The address this listener is bound to.
    ///
    /// # Errors
    /// When the OS cannot report the local address.
    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    /// Serve redirects until `shutdown` resolves.
    ///
    /// # Errors
    /// As [`crate::serve`].
    pub async fn serve(self, shutdown: impl Future<Output = ()> + Send) -> Result<(), ServeError> {
        crate::serve(self.listener, redirect_router(self.target_port), shutdown).await
    }
}

/// The router behind [`RedirectListener`], for in-process tests.
///
/// Every method and path gets `308 Permanent Redirect` to `https://{host}{path?query}`, the
/// request's `Host` port dropped and `target_port` added when given. A missing or malformed
/// `Host` is `400 missing host`. Responses are `Cache-Control: no-store` with an empty body.
pub fn redirect_router(target_port: Option<u16>) -> Router {
    Router::new().fallback(move |req: Request| async move { redirect(&req, target_port) })
}

fn redirect(req: &Request, target_port: Option<u16>) -> Response {
    let host = req
        .headers()
        .get(HOST)
        .and_then(|v| v.to_str().ok())
        .or_else(|| req.uri().authority().map(http::uri::Authority::as_str))
        .and_then(host_without_port);
    let Some(host) = host else {
        return (
            StatusCode::BAD_REQUEST,
            [
                (
                    CONTENT_TYPE,
                    HeaderValue::from_static("text/plain; charset=utf-8"),
                ),
                (CACHE_CONTROL, HeaderValue::from_static("no-store")),
            ],
            "missing host",
        )
            .into_response();
    };
    let path = req
        .uri()
        .path_and_query()
        .map_or("/", http::uri::PathAndQuery::as_str);
    let location = target_port.map_or_else(
        || format!("https://{host}{path}"),
        |port| format!("https://{host}:{port}{path}"),
    );
    let Ok(location) = HeaderValue::from_str(&location) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let mut res = Response::new(Body::empty());
    *res.status_mut() = StatusCode::PERMANENT_REDIRECT;
    res.headers_mut().insert(LOCATION, location);
    res.headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

/// `example.com:8080` → `example.com`; `[::1]:8080` → `[::1]`; anything malformed → `None`.
fn host_without_port(host: &str) -> Option<&str> {
    let host = host.trim();
    if let Some(rest) = host.strip_prefix('[') {
        let (inner, after) = rest.split_once(']')?;
        let valid = !inner.is_empty()
            && inner
                .chars()
                .all(|c| c.is_ascii_hexdigit() || matches!(c, ':' | '.'));
        let port_ok = after.is_empty()
            || after
                .strip_prefix(':')
                .is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
        return (valid && port_ok).then(|| &host[..inner.len() + 2]);
    }
    let name = match host.rsplit_once(':') {
        Some((name, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => name,
        Some(_) => return None,
        None => host,
    };
    let valid = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_'));
    valid.then_some(name)
}

#[cfg(test)]
mod tests {
    use super::host_without_port;

    #[test]
    fn host_parsing() {
        assert_eq!(host_without_port("example.com"), Some("example.com"));
        assert_eq!(host_without_port("example.com:8080"), Some("example.com"));
        assert_eq!(host_without_port("[::1]:8080"), Some("[::1]"));
        assert_eq!(host_without_port("[::1]"), Some("[::1]"));
        assert_eq!(host_without_port("[::1"), None);
        assert_eq!(host_without_port("[]"), None);
        assert_eq!(host_without_port(""), None);
        assert_eq!(host_without_port("bad host"), None);
        assert_eq!(host_without_port("exa/mple.com"), None);
        assert_eq!(host_without_port("example.com:"), None);
        assert_eq!(host_without_port("example.com:8o"), None);
    }
}
