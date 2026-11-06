//! `IntoResponse` and extractor-rejection conversions (feature `axum`).

use axum::extract::rejection::{JsonRejection, PathRejection, QueryRejection};
use axum::response::{IntoResponse, Response};
use http::StatusCode;
use http::header::CONTENT_TYPE;

use crate::{ApiError, RequestId};

impl IntoResponse for ApiError {
    /// Renders the body and, when the request id is known, inserts [`RequestId`] into the
    /// response extensions so the server layer can echo it without reading the body.
    fn into_response(self) -> Response {
        let rendered = self.render();
        let mut response = (
            rendered.status,
            [(CONTENT_TYPE, rendered.content_type)],
            rendered.body,
        )
            .into_response();
        if let Some(id) = rendered.request_id {
            response.extensions_mut().insert(RequestId(id));
        }
        response
    }
}

impl From<JsonRejection> for ApiError {
    /// Missing `content-type: application/json` → 415 `unsupported_media_type`; every other
    /// rejection → 400 `invalid_json`. The message is axum's own user-facing text.
    fn from(rejection: JsonRejection) -> Self {
        match rejection {
            JsonRejection::MissingJsonContentType(_) => Self::new(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "unsupported_media_type",
                rejection.body_text(),
            ),
            other => Self::bad_request("invalid_json", other.body_text()),
        }
    }
}

impl From<PathRejection> for ApiError {
    /// 400 `invalid_path`.
    fn from(rejection: PathRejection) -> Self {
        Self::bad_request("invalid_path", rejection.body_text())
    }
}

impl From<QueryRejection> for ApiError {
    /// 400 `invalid_query`.
    fn from(rejection: QueryRejection) -> Self {
        Self::bad_request("invalid_query", rejection.body_text())
    }
}
