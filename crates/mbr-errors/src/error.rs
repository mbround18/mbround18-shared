//! [`ApiError`]: status, stable code, user-safe message, hidden cause.

use std::borrow::Cow;
use std::error::Error;
use std::fmt;

use http::StatusCode;

use crate::format::ErrorFormat;

type Cause = Box<dyn Error + Send + Sync + 'static>;

/// An API error: an HTTP status, a stable `snake_case` code, a user-safe message, and
/// optionally a request id and a hidden cause.
///
/// The cause is logged when the error is rendered and never reaches the response body.
pub struct ApiError {
    pub(crate) status: StatusCode,
    pub(crate) code: Cow<'static, str>,
    pub(crate) message: Cow<'static, str>,
    pub(crate) request_id: Option<String>,
    pub(crate) cause: Option<Cause>,
    pub(crate) cause_kind: Option<&'static str>,
    pub(crate) format: Option<ErrorFormat>,
}

impl ApiError {
    /// An error with an explicit status. `status` must be 4xx or 5xx: anything else is a
    /// `debug_assert!` failure in debug builds and is clamped to 500 in release builds.
    ///
    /// # Panics
    /// In debug builds, when `status` is not a client or server error.
    pub fn new(
        status: StatusCode,
        code: impl Into<Cow<'static, str>>,
        message: impl Into<Cow<'static, str>>,
    ) -> Self {
        let is_error = status.is_client_error() || status.is_server_error();
        debug_assert!(is_error, "ApiError status must be 4xx/5xx, got {status}");
        Self {
            status: if is_error {
                status
            } else {
                StatusCode::INTERNAL_SERVER_ERROR
            },
            code: code.into(),
            message: message.into(),
            request_id: None,
            cause: None,
            cause_kind: None,
            format: None,
        }
    }

    /// 400.
    pub fn bad_request(
        code: impl Into<Cow<'static, str>>,
        message: impl Into<Cow<'static, str>>,
    ) -> Self {
        Self::new(StatusCode::BAD_REQUEST, code, message)
    }

    /// 401.
    pub fn unauthorized(
        code: impl Into<Cow<'static, str>>,
        message: impl Into<Cow<'static, str>>,
    ) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, code, message)
    }

    /// 403.
    pub fn forbidden(
        code: impl Into<Cow<'static, str>>,
        message: impl Into<Cow<'static, str>>,
    ) -> Self {
        Self::new(StatusCode::FORBIDDEN, code, message)
    }

    /// 404.
    pub fn not_found(
        code: impl Into<Cow<'static, str>>,
        message: impl Into<Cow<'static, str>>,
    ) -> Self {
        Self::new(StatusCode::NOT_FOUND, code, message)
    }

    /// 409.
    pub fn conflict(
        code: impl Into<Cow<'static, str>>,
        message: impl Into<Cow<'static, str>>,
    ) -> Self {
        Self::new(StatusCode::CONFLICT, code, message)
    }

    /// 422.
    pub fn unprocessable(
        code: impl Into<Cow<'static, str>>,
        message: impl Into<Cow<'static, str>>,
    ) -> Self {
        Self::new(StatusCode::UNPROCESSABLE_ENTITY, code, message)
    }

    /// 429.
    pub fn too_many_requests(
        code: impl Into<Cow<'static, str>>,
        message: impl Into<Cow<'static, str>>,
    ) -> Self {
        Self::new(StatusCode::TOO_MANY_REQUESTS, code, message)
    }

    /// 500 `internal` / `internal server error`, with `cause` logged at `ERROR` on render and
    /// hidden from the client. `error.kind` is the cause's type name.
    pub fn internal<E: Error + Send + Sync + 'static>(cause: E) -> Self {
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "internal server error",
        )
        .with_cause(cause)
    }

    /// Attach the request id that goes into the body and the response extensions.
    #[must_use]
    pub fn with_request_id(mut self, id: impl Into<String>) -> Self {
        self.request_id = Some(id.into());
        self
    }

    /// Attach a cause. On render it is logged (`ERROR` for 500s, `WARN` otherwise) and never
    /// serialised.
    #[must_use]
    pub fn with_cause<E: Error + Send + Sync + 'static>(mut self, cause: E) -> Self {
        self.cause_kind = Some(std::any::type_name::<E>());
        self.cause = Some(Box::new(cause));
        self
    }

    /// Override the process-wide [`ErrorFormat`] for this error only.
    #[must_use]
    pub const fn format(mut self, f: ErrorFormat) -> Self {
        self.format = Some(f);
        self
    }

    /// HTTP status.
    #[must_use]
    pub const fn status(&self) -> StatusCode {
        self.status
    }

    /// Stable machine-readable code.
    #[must_use]
    pub fn code(&self) -> &str {
        &self.code
    }

    /// User-safe message.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Request id set with [`ApiError::with_request_id`].
    #[must_use]
    pub fn request_id(&self) -> Option<&str> {
        self.request_id.as_deref()
    }

    /// `error.kind` as it will be logged: the cause's type name, else the code.
    #[must_use]
    pub fn kind(&self) -> &str {
        self.cause_kind.unwrap_or(&self.code)
    }
}

impl fmt::Display for ApiError {
    /// `{status} {code}: {message}`. Never the cause.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}: {}", self.status, self.code, self.message)
    }
}

impl fmt::Debug for ApiError {
    /// Includes the cause: `Debug` is for logs, not bodies.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApiError")
            .field("status", &self.status)
            .field("code", &self.code)
            .field("message", &self.message)
            .field("request_id", &self.request_id)
            .field("cause", &self.cause)
            .field("cause_kind", &self.cause_kind)
            .field("format", &self.format)
            .finish()
    }
}

impl Error for ApiError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.cause.as_deref().map(|c| c as &(dyn Error + 'static))
    }
}
