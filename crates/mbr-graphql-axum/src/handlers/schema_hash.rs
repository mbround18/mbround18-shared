//! `GET <path>/schema-hash` and the `X-Contract-Hash` response header.

use axum::response::{IntoResponse, Response};
use http::header::{CONTENT_TYPE, HeaderName, HeaderValue};

/// `X-Contract-Hash`.
pub static X_CONTRACT_HASH: HeaderName = HeaderName::from_static("x-contract-hash");

pub(crate) fn body(hash: &'static str) -> Response {
    (
        [(
            CONTENT_TYPE,
            HeaderValue::from_static("text/plain; charset=utf-8"),
        )],
        hash,
    )
        .into_response()
}

pub(crate) fn stamp(mut resp: Response, hash: Option<&'static str>) -> Response {
    if let Some(h) = hash
        && let Ok(v) = HeaderValue::from_str(h)
    {
        resp.headers_mut().insert(X_CONTRACT_HASH.clone(), v);
    }
    resp
}
