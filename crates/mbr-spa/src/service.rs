//! [`SiteService`]: the decision table and cache classes from `contracts/spa-semantics.md`.

use std::convert::Infallible;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::task::{Context, Poll};

use axum::body::Body;
use axum::response::{IntoResponse, Response};
use http::header::{ALLOW, CACHE_CONTROL, CONTENT_TYPE};
use http::{HeaderValue, Method, Request, StatusCode};
use mbr_errors::ApiError;
use tower::{Service, ServiceExt as _};
use tower_http::services::fs::ServeFileSystemResponseBody;
use tower_http::services::{ServeDir, ServeFile};

use crate::StaticSite;
use crate::path::{PathClass, classify, decode};

/// `tracing` target of this crate.
pub(crate) const TARGET: &str = "mbr_spa";

/// Error code for hidden, traversing and missing-asset paths.
pub const NOT_FOUND: &str = "not_found";
/// Error code for paths under an API prefix that no route claimed.
pub const ROUTE_NOT_FOUND: &str = "route_not_found";

const IMMUTABLE: HeaderValue = HeaderValue::from_static("public, max-age=31536000, immutable");
const NO_CACHE: HeaderValue = HeaderValue::from_static("no-cache");
/// Service worker file names. A cached worker keeps serving the old app shell, so these
/// always revalidate, wherever they sit (`registerOfflineShell` takes any path).
const SERVICE_WORKERS: &[&str] = &["sw.js", "service-worker.js"];
const NO_STORE: HeaderValue = HeaderValue::from_static("no-store");

type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

/// Serves a [`StaticSite`]; `Clone` and infallible, for `Router::fallback_service`.
#[derive(Clone, Debug)]
pub struct SiteService {
    site: StaticSite,
    files: ServeDir,
}

impl SiteService {
    pub(crate) fn new(site: StaticSite) -> Self {
        let files = ServeDir::new(&*site.dir)
            .append_index_html_on_directories(false)
            .precompressed_br()
            .precompressed_gzip();
        Self { site, files }
    }

    /// The site this service serves.
    #[must_use]
    pub const fn site(&self) -> &StaticSite {
        &self.site
    }

    async fn respond(self, req: Request<Body>) -> Response {
        let method = req.method().clone();
        if method != Method::GET && method != Method::HEAD {
            return method_not_allowed();
        }
        let (parts, _body) = req.into_parts();
        let path = decode(parts.uri.path()).into_owned();
        match classify(&path, &self.site.api_prefixes) {
            PathClass::Hidden | PathClass::Traversal => {
                return no_store(ApiError::not_found(NOT_FOUND, "not found").into_response());
            }
            PathClass::Api => {
                return no_store(
                    ApiError::not_found(ROUTE_NOT_FOUND, "no such route").into_response(),
                );
            }
            PathClass::Asset { .. } | PathClass::Extensionless => {}
        }

        // Row 4: a regular file under `dir`, refusing symlinks that escape it.
        if path != "/" && !path.ends_with('/') {
            let relative = path.trim_start_matches('/');
            match tokio::fs::canonicalize(self.site.dir.join(relative)).await {
                Ok(target) if !target.starts_with(&*self.site.dir) => {
                    tracing::warn!(target: TARGET, path = %path, "symlink escapes static dir");
                    return no_store(ApiError::not_found(NOT_FOUND, "not found").into_response());
                }
                Ok(target) if target.is_file() => {
                    let served = self
                        .files
                        .clone()
                        .oneshot(rebuild(&parts, parts.uri.clone()))
                        .await;
                    let response = match served {
                        Ok(response) => convert(response),
                        Err(never) => match never {},
                    };
                    if response.status() != StatusCode::NOT_FOUND {
                        return self.cached(&path, response);
                    }
                }
                Ok(_) | Err(_) => {}
            }
        }

        // Row 5: an extension means a real asset was expected.
        if matches!(classify(&path, &[]), PathClass::Asset { .. }) {
            return no_store(ApiError::not_found(NOT_FOUND, "not found").into_response());
        }

        // Rows 6-8: `<path>.html` / `<path>/index.html` → 404.html (404) → index.html (200).
        for candidate in self.html_candidates(&path) {
            if tokio::fs::metadata(&candidate)
                .await
                .is_ok_and(|m| m.is_file())
            {
                return self
                    .serve_html(&candidate, &parts, StatusCode::OK, &path)
                    .await;
            }
        }
        let not_found_page = self.site.dir.join("404.html");
        if tokio::fs::metadata(&not_found_page)
            .await
            .is_ok_and(|m| m.is_file())
        {
            return self
                .serve_html(&not_found_page, &parts, StatusCode::NOT_FOUND, &path)
                .await;
        }
        let index = self.site.dir.join("index.html");
        self.serve_html(&index, &parts, StatusCode::OK, &path).await
    }

    fn html_candidates(&self, path: &str) -> Vec<PathBuf> {
        let relative = path.trim_matches('/');
        if relative.is_empty() {
            return vec![self.site.dir.join("index.html")];
        }
        let mut candidates = Vec::with_capacity(2);
        if !path.ends_with('/') {
            candidates.push(self.site.dir.join(format!("{relative}.html")));
        }
        candidates.push(self.site.dir.join(relative).join("index.html"));
        candidates
    }

    async fn serve_html(
        &self,
        file: &Path,
        parts: &http::request::Parts,
        status: StatusCode,
        path: &str,
    ) -> Response {
        let served = ServeFile::new(file)
            .precompressed_br()
            .precompressed_gzip()
            .oneshot(rebuild(parts, http::Uri::from_static("/")))
            .await;
        let mut response = match served {
            Ok(response) => convert(response),
            Err(never) => match never {},
        };
        if response.status().is_success() {
            *response.status_mut() = status;
        }
        self.cached(path, response)
    }

    /// Add the cache class to a 2xx (or the row-7 404).
    fn cached(&self, path: &str, mut response: Response) -> Response {
        let value = if self
            .site
            .immutable_prefixes
            .iter()
            .any(|p| path.starts_with(p.as_str()))
        {
            IMMUTABLE
        } else if is_html(&response) || is_service_worker(path) {
            NO_CACHE
        } else {
            let secs = self.site.other_max_age.as_secs();
            HeaderValue::from_str(&format!("public, max-age={secs}"))
                .unwrap_or_else(|_| HeaderValue::from_static("public, max-age=3600"))
        };
        response.headers_mut().insert(CACHE_CONTROL, value);
        response
    }
}

impl Service<Request<Body>> for SiteService {
    type Response = Response;
    type Error = Infallible;
    type Future = BoxFuture<Result<Response, Infallible>>;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, req: Request<Body>) -> Self::Future {
        let this = self.clone();
        Box::pin(async move { Ok(this.respond(req).await) })
    }
}

/// A bodiless copy of the inbound request (method and headers) at `uri`, for the file services.
fn rebuild(parts: &http::request::Parts, uri: http::Uri) -> Request<Body> {
    let mut req = Request::new(Body::empty());
    *req.method_mut() = parts.method.clone();
    *req.uri_mut() = uri;
    *req.headers_mut() = parts.headers.clone();
    req
}

fn convert(response: http::Response<ServeFileSystemResponseBody>) -> Response {
    response.map(Body::new)
}

fn is_html(response: &Response) -> bool {
    response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.starts_with("text/html"))
}

fn is_service_worker(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    SERVICE_WORKERS.contains(&name)
}

fn no_store(mut response: Response) -> Response {
    response.headers_mut().insert(CACHE_CONTROL, NO_STORE);
    response
}

fn method_not_allowed() -> Response {
    let mut response = StatusCode::METHOD_NOT_ALLOWED.into_response();
    response
        .headers_mut()
        .insert(ALLOW, HeaderValue::from_static("GET, HEAD"));
    no_store(response)
}
