//! In-process requests against an axum `Router` with typed JSON helpers.

use std::any::type_name;
use std::future::Future;

use axum::Router;
use axum::body::Body;
use bytes::Bytes;
use http::{HeaderMap, Method, Request, Response, StatusCode, header};
use http_body_util::{BodyExt as _, LengthLimitError, Limited};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tower::ServiceExt as _;

/// Largest response body the helpers will collect before panicking.
pub const MAX_BODY_BYTES: usize = 16 * 1024 * 1024;

/// Drive `req` through a clone of `app` and collect the response body (capped at
/// [`MAX_BODY_BYTES`]).
///
/// # Panics
/// If the router returns an error (axum routers are infallible; this is defensive) or the body
/// exceeds [`MAX_BODY_BYTES`].
pub async fn oneshot(app: &Router, req: Request<Body>) -> Response<Bytes> {
    let response = app
        .clone()
        .oneshot(req)
        .await
        .unwrap_or_else(|err| panic!("router returned an error: {err}"));
    let (parts, body) = response.into_parts();
    let bytes = match Limited::new(body, MAX_BODY_BYTES).collect().await {
        Ok(collected) => collected.to_bytes(),
        Err(err) if err.downcast_ref::<LengthLimitError>().is_some() => {
            panic!("response body exceeded 16 MiB ({MAX_BODY_BYTES} bytes)")
        }
        Err(err) => panic!("failed to read response body: {err}"),
    };
    Response::from_parts(parts, bytes)
}

/// [`oneshot`] and deserialise the body as JSON into `T`. An empty body (a bare `405`, a `204`)
/// deserialises as JSON `null`, so `T = serde_json::Value` works for every status.
///
/// # Panics
/// With the status and the raw body when the body is not valid `T`.
pub async fn send<T: DeserializeOwned>(app: &Router, req: Request<Body>) -> (StatusCode, T) {
    let response = oneshot(app, req).await;
    let status = response.status();
    let body = response.into_body();
    let json: &[u8] = if body.is_empty() { b"null" } else { &body };
    let value = serde_json::from_slice(json).unwrap_or_else(|err| {
        panic!(
            "failed to deserialise {}: {err}\nstatus: {status}\nbody: {}",
            type_name::<T>(),
            String::from_utf8_lossy(&body)
        )
    });
    (status, value)
}

/// [`oneshot`] returning status, headers and raw bytes.
pub async fn send_raw(app: &Router, req: Request<Body>) -> (StatusCode, HeaderMap, Bytes) {
    let response = oneshot(app, req).await;
    let (parts, body) = response.into_parts();
    (parts.status, parts.headers, body)
}

/// `method path` with a JSON body, deserialised response.
///
/// # Panics
/// If `method` is not a valid HTTP method, or as [`send`].
pub fn send_json<'a, M, B, T>(
    app: &'a Router,
    method: M,
    path: &str,
    body: &B,
) -> impl Future<Output = (StatusCode, T)> + Send + 'a
where
    M: TryInto<Method>,
    B: Serialize + ?Sized,
    T: DeserializeOwned + 'a,
{
    // The request is built synchronously so `M` and `B` (not necessarily `Send`) are never held
    // across an await and the returned future is `Send`.
    let req = request(method, path).json(body);
    send(app, req)
}

/// `GET path`, deserialised response.
pub async fn get_json<T: DeserializeOwned>(app: &Router, path: &str) -> (StatusCode, T) {
    send(app, request(Method::GET, path).empty()).await
}

/// `GET path`, raw response.
pub async fn get_bytes(app: &Router, path: &str) -> (StatusCode, HeaderMap, Bytes) {
    send_raw(app, request(Method::GET, path).empty()).await
}

/// Start building a request. Finish it with [`RequestBuilderExt::json`] or
/// [`RequestBuilderExt::empty`].
///
/// # Panics
/// If `method` is not a valid HTTP method.
pub fn request<M: TryInto<Method>>(method: M, path: &str) -> http::request::Builder {
    let method: Method = method
        .try_into()
        .ok()
        .unwrap_or_else(|| panic!("invalid HTTP method for {path}"));
    Request::builder().method(method).uri(path)
}

/// Finishers and common headers for [`http::request::Builder`].
pub trait RequestBuilderExt: Sized {
    /// Set `content-type: application/json` and serialise `body`.
    ///
    /// # Panics
    /// If `body` fails to serialise or the builder holds an invalid part.
    fn json<B: Serialize + ?Sized>(self, body: &B) -> Request<Body>;
    /// Finish with an empty body.
    ///
    /// # Panics
    /// If the builder holds an invalid part.
    fn empty(self) -> Request<Body>;
    /// Add `authorization: Bearer <token>`.
    #[must_use]
    fn bearer(self, token: &str) -> Self;
}

impl RequestBuilderExt for http::request::Builder {
    fn json<B: Serialize + ?Sized>(self, body: &B) -> Request<Body> {
        let bytes = serde_json::to_vec(body).expect("request body serialises to JSON");
        self.header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(bytes))
            .expect("valid request")
    }

    fn empty(self) -> Request<Body> {
        self.body(Body::empty()).expect("valid request")
    }

    fn bearer(self, token: &str) -> Self {
        self.header(header::AUTHORIZATION, format!("Bearer {token}"))
    }
}
