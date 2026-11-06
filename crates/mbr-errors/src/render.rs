//! Turn an [`ApiError`] into status, content type and body; log it exactly once.

use http::StatusCode;
use serde::Serialize;

use crate::error::ApiError;
use crate::format::{ErrorFormat, default_format, problem_type};
use crate::request_id;

/// The wire form of an [`ApiError`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rendered {
    /// HTTP status.
    pub status: StatusCode,
    /// `application/json` or `application/problem+json`.
    pub content_type: &'static str,
    /// Serialised JSON body.
    pub body: String,
    /// Request id placed in the body, when known.
    pub request_id: Option<String>,
}

#[derive(Serialize)]
struct Simple<'a> {
    error: &'a str,
    code: &'a str,
    #[serde(rename = "requestId", skip_serializing_if = "Option::is_none")]
    request_id: Option<&'a str>,
}

#[derive(Serialize)]
struct Problem<'a> {
    #[serde(rename = "type")]
    type_: &'a str,
    title: &'a str,
    status: u16,
    code: &'a str,
    detail: &'a str,
    #[serde(rename = "requestId", skip_serializing_if = "Option::is_none")]
    request_id: Option<&'a str>,
}

impl ApiError {
    /// Emit the single log event for this error: `ERROR` for a 5xx with a cause, `WARN` for any
    /// other error with a cause, `DEBUG` otherwise.
    pub(crate) fn log(&self) {
        let status = self.status;
        let code = self.code.as_ref();
        let kind = self.cause_kind.unwrap_or(code);
        let scoped = request_id::current();
        let id = self
            .request_id
            .as_deref()
            .or_else(|| scoped.as_ref().map(|id| id.0.as_str()));
        match &self.cause {
            Some(cause) if status.is_server_error() => tracing::error!(
                target: "mbr_errors",
                error = %cause,
                error.kind = kind,
                code = code,
                status = status.as_u16(),
                request_id = id,
                "internal server error"
            ),
            Some(cause) => tracing::warn!(
                target: "mbr_errors",
                error = %cause,
                error.kind = kind,
                code = code,
                status = status.as_u16(),
                request_id = id,
                "{}", self.message
            ),
            None => tracing::debug!(
                target: "mbr_errors",
                code = code,
                error.kind = kind,
                status = status.as_u16(),
                request_id = id,
                "{}", self.message
            ),
        }
    }

    /// Build the response body and emit the one log event for this error.
    ///
    /// The request id is the one set with [`ApiError::with_request_id`], else the enclosing
    /// [`request_id::scope`]. Rendering consumes the error, so the log line cannot repeat.
    #[must_use]
    pub fn render(self) -> Rendered {
        self.log();
        let request_id = self
            .request_id
            .or_else(|| request_id::current().map(|id| id.0));
        let status = self.status;
        let code = self.code.as_ref();
        let id = request_id.as_deref();

        let format = self.format.unwrap_or_else(default_format);
        let (content_type, body) = match format {
            ErrorFormat::Simple => (
                "application/json",
                serde_json::to_string(&Simple {
                    error: &self.message,
                    code,
                    request_id: id,
                }),
            ),
            ErrorFormat::Problem => (
                "application/problem+json",
                serde_json::to_string(&Problem {
                    type_: problem_type(code),
                    title: status.canonical_reason().unwrap_or("Error"),
                    status: status.as_u16(),
                    code,
                    detail: &self.message,
                    request_id: id,
                }),
            ),
        };
        // Serialising a struct of strings and a u16 cannot fail.
        let body = body.unwrap_or_default();
        Rendered {
            status,
            content_type,
            body,
            request_id,
        }
    }
}
