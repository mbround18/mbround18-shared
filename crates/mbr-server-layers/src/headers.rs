//! [`SecurityHeaders`], the [`Csp`] builder and [`SecurityHeadersLayer`] (if-not-present).

use std::sync::Arc;
use std::task::{Context, Poll};

use axum::extract::Request;
use axum::response::Response;
use http::header::{self, HeaderMap, HeaderName, HeaderValue};
use tower::{Layer, Service};

use crate::util::{BoxFuture, take_ready};

/// `Strict-Transport-Security` value used when HSTS is enabled: two years, subdomains included.
pub const HSTS_VALUE: &str = "max-age=63072000; includeSubDomains";

const PERMISSIONS_POLICY: HeaderName = HeaderName::from_static("permissions-policy");
const CROSS_ORIGIN_OPENER_POLICY: HeaderName =
    HeaderName::from_static("cross-origin-opener-policy");
const CSP_REPORT_ONLY: HeaderName = HeaderName::from_static("content-security-policy-report-only");

/// A `Content-Security-Policy` value, built directive by directive.
///
/// Directives render in insertion order so the header reads the way it was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Csp {
    directives: Vec<(&'static str, Vec<String>)>,
    report_only: bool,
}

impl Default for Csp {
    fn default() -> Self {
        Self::strict()
    }
}

impl Csp {
    /// `default-src 'self'; frame-ancestors 'none'; base-uri 'self'; form-action 'self';
    /// object-src 'none'`: no third-party scripts, no framing, no plugins.
    #[must_use]
    pub fn strict() -> Self {
        Self {
            directives: Vec::new(),
            report_only: false,
        }
        .directive("default-src", ["'self'"])
        .directive("frame-ancestors", ["'none'"])
        .directive("base-uri", ["'self'"])
        .directive("form-action", ["'self'"])
        .directive("object-src", ["'none'"])
    }

    /// An empty policy, for building one from scratch.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            directives: Vec::new(),
            report_only: false,
        }
    }

    /// Set `name` to `sources`, replacing any earlier value for the same directive.
    #[must_use]
    pub fn directive(
        mut self,
        name: &'static str,
        sources: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        let sources: Vec<String> = sources.into_iter().map(Into::into).collect();
        if let Some(slot) = self.directives.iter_mut().find(|(n, _)| *n == name) {
            slot.1 = sources;
        } else {
            self.directives.push((name, sources));
        }
        self
    }

    /// `script-src`.
    #[must_use]
    pub fn script_src(self, sources: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.directive("script-src", sources)
    }

    /// `style-src`.
    #[must_use]
    pub fn style_src(self, sources: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.directive("style-src", sources)
    }

    /// `connect-src`.
    #[must_use]
    pub fn connect_src(self, sources: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.directive("connect-src", sources)
    }

    /// `img-src`.
    #[must_use]
    pub fn img_src(self, sources: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.directive("img-src", sources)
    }

    /// `font-src`.
    #[must_use]
    pub fn font_src(self, sources: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.directive("font-src", sources)
    }

    /// `frame-ancestors`.
    #[must_use]
    pub fn frame_ancestors(self, sources: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.directive("frame-ancestors", sources)
    }

    /// Send as `Content-Security-Policy-Report-Only` instead of enforcing.
    #[must_use]
    pub const fn report_only(mut self, report_only: bool) -> Self {
        self.report_only = report_only;
        self
    }

    /// `Content-Security-Policy` or `Content-Security-Policy-Report-Only`.
    #[must_use]
    pub const fn header_name(&self) -> HeaderName {
        if self.report_only {
            CSP_REPORT_ONLY
        } else {
            header::CONTENT_SECURITY_POLICY
        }
    }

    /// The rendered policy.
    #[must_use]
    pub fn header_value(&self) -> HeaderValue {
        let rendered = self.to_string();
        HeaderValue::from_str(&rendered)
            .unwrap_or_else(|_| HeaderValue::from_static("default-src 'none'"))
    }
}

impl std::fmt::Display for Csp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (i, (name, sources)) in self.directives.iter().enumerate() {
            if i > 0 {
                f.write_str("; ")?;
            }
            f.write_str(name)?;
            for source in sources {
                f.write_str(" ")?;
                f.write_str(source)?;
            }
        }
        Ok(())
    }
}

/// The response headers added when a handler has not set them itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecurityHeaders {
    headers: HeaderMap,
    csp: Option<Csp>,
}

impl Default for SecurityHeaders {
    fn default() -> Self {
        Self::new()
    }
}

impl SecurityHeaders {
    /// The hardened default set; HSTS off (enable it where TLS terminates).
    #[must_use]
    pub fn new() -> Self {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        );
        headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
        headers.insert(
            header::REFERRER_POLICY,
            HeaderValue::from_static("strict-origin-when-cross-origin"),
        );
        headers.insert(
            PERMISSIONS_POLICY,
            HeaderValue::from_static("camera=(), microphone=(), geolocation=()"),
        );
        headers.insert(
            CROSS_ORIGIN_OPENER_POLICY,
            HeaderValue::from_static("same-origin"),
        );
        Self {
            headers,
            csp: Some(Csp::strict()),
        }
    }

    /// Set (or override) one header. Setting a CSP header this way replaces the [`Csp`].
    #[must_use]
    pub fn set(mut self, name: HeaderName, value: HeaderValue) -> Self {
        if name == header::CONTENT_SECURITY_POLICY || name == CSP_REPORT_ONLY {
            self.csp = None;
        }
        self.headers.insert(name, value);
        self
    }

    /// Remove one header from the set (the layer then leaves it alone entirely).
    #[must_use]
    pub fn unset(mut self, name: &HeaderName) -> Self {
        if *name == header::CONTENT_SECURITY_POLICY || *name == CSP_REPORT_ONLY {
            self.csp = None;
        }
        self.headers.remove(name);
        self
    }

    /// Replace the policy.
    #[must_use]
    pub fn csp(mut self, csp: Csp) -> Self {
        self.headers.remove(&header::CONTENT_SECURITY_POLICY);
        self.headers.remove(&CSP_REPORT_ONLY);
        self.csp = Some(csp);
        self
    }

    /// Add or remove `Strict-Transport-Security` ([`HSTS_VALUE`]).
    #[must_use]
    pub fn hsts(mut self, enabled: bool) -> Self {
        if enabled {
            self.headers.insert(
                header::STRICT_TRANSPORT_SECURITY,
                HeaderValue::from_static(HSTS_VALUE),
            );
        } else {
            self.headers.remove(&header::STRICT_TRANSPORT_SECURITY);
        }
        self
    }

    /// Every header the layer will add, CSP included.
    #[must_use]
    pub fn render(&self) -> Vec<(HeaderName, HeaderValue)> {
        let mut out: Vec<(HeaderName, HeaderValue)> = self
            .headers
            .iter()
            .map(|(n, v)| (n.clone(), v.clone()))
            .collect();
        if let Some(csp) = &self.csp {
            out.push((csp.header_name(), csp.header_value()));
        }
        out
    }

    /// The layer that applies this set.
    #[must_use]
    pub fn layer(&self) -> SecurityHeadersLayer {
        SecurityHeadersLayer::new(self)
    }
}

/// Adds the [`SecurityHeaders`] to every response that does not already carry them.
#[derive(Clone, Debug)]
pub struct SecurityHeadersLayer {
    headers: Arc<[(HeaderName, HeaderValue)]>,
}

impl SecurityHeadersLayer {
    /// Apply `headers`.
    #[must_use]
    pub fn new(headers: &SecurityHeaders) -> Self {
        Self {
            headers: headers.render().into(),
        }
    }
}

impl<S> Layer<S> for SecurityHeadersLayer {
    type Service = SecurityHeadersService<S>;

    fn layer(&self, inner: S) -> Self::Service {
        SecurityHeadersService {
            inner,
            headers: Arc::clone(&self.headers),
        }
    }
}

/// Service produced by [`SecurityHeadersLayer`].
#[derive(Clone, Debug)]
pub struct SecurityHeadersService<S> {
    inner: S,
    headers: Arc<[(HeaderName, HeaderValue)]>,
}

impl<S> Service<Request> for SecurityHeadersService<S>
where
    S: Service<Request, Response = Response> + Clone + Send + 'static,
    S::Future: Send + 'static,
{
    type Response = Response;
    type Error = S::Error;
    type Future = BoxFuture<Result<Response, S::Error>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, req: Request) -> Self::Future {
        let mut inner = take_ready(&mut self.inner);
        let headers = Arc::clone(&self.headers);
        Box::pin(async move {
            let mut response = inner.call(req).await?;
            let map = response.headers_mut();
            for (name, value) in headers.iter() {
                if !map.contains_key(name) {
                    map.insert(name.clone(), value.clone());
                }
            }
            Ok(response)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strict_csp_renders_in_contract_order() {
        assert_eq!(
            Csp::strict().to_string(),
            "default-src 'self'; frame-ancestors 'none'; base-uri 'self'; form-action 'self'; object-src 'none'"
        );
    }

    #[test]
    fn directive_replaces_in_place() {
        let csp = Csp::strict().frame_ancestors(["'self'"]);
        assert!(csp.to_string().contains("frame-ancestors 'self'; base-uri"));
        assert_eq!(csp.to_string().matches("frame-ancestors").count(), 1);
    }

    #[test]
    fn report_only_changes_the_header_name() {
        assert_eq!(
            Csp::strict().report_only(true).header_name(),
            CSP_REPORT_ONLY
        );
        assert_eq!(Csp::strict().header_name(), header::CONTENT_SECURITY_POLICY);
    }

    #[test]
    fn set_csp_header_disables_the_builder() {
        let headers = SecurityHeaders::new().set(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("default-src 'none'"),
        );
        let rendered = headers.render();
        let csps: Vec<_> = rendered
            .iter()
            .filter(|(n, _)| *n == header::CONTENT_SECURITY_POLICY)
            .collect();
        assert_eq!(csps.len(), 1);
        assert_eq!(csps[0].1, "default-src 'none'");
    }

    #[test]
    fn hsts_toggles() {
        let on = SecurityHeaders::new().hsts(true);
        assert!(
            on.render()
                .iter()
                .any(|(n, v)| *n == header::STRICT_TRANSPORT_SECURITY && v == HSTS_VALUE)
        );
        let off = on.hsts(false);
        assert!(
            !off.render()
                .iter()
                .any(|(n, _)| *n == header::STRICT_TRANSPORT_SECURITY)
        );
    }
}
