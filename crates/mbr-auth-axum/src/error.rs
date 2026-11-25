//! Browser-facing rejections: the `AuthError` table rendered through `mbr-errors`, plus the
//! `loginUrl` hint and cookie clearing the contract requires.

use axum::response::{IntoResponse, Response};
use http::header::{CACHE_CONTROL, CONTENT_TYPE, SET_COOKIE};
use http::{HeaderValue, StatusCode};
use mbr_auth_core::AuthError;
use mbr_errors::{ApiError, RequestId};

use crate::CookieConfig;

/// `Cache-Control: no-store`, set on every auth response.
pub(crate) const NO_STORE: HeaderValue = HeaderValue::from_static("no-store");

/// Add `Cache-Control: no-store` to `response`.
#[must_use]
pub fn no_store(mut response: Response) -> Response {
    response.headers_mut().insert(CACHE_CONTROL, NO_STORE);
    response
}

/// A failed extraction or route: an [`ApiError`] body, optionally a `loginUrl` and cookie
/// deletions.
#[derive(Debug)]
pub struct AuthRejection(Box<Inner>);

#[derive(Debug)]
struct Inner {
    api: ApiError,
    extra: Vec<(&'static str, serde_json::Value)>,
    cookies: Vec<HeaderValue>,
}

impl AuthRejection {
    /// Wrap an [`ApiError`].
    #[must_use]
    pub fn from_api(api: ApiError) -> Self {
        Self(Box::new(Inner {
            api,
            extra: Vec::new(),
            cookies: Vec::new(),
        }))
    }

    /// 503 `provider_unavailable`: no identity provider is configured.
    #[must_use]
    pub fn provider_unavailable() -> Self {
        Self::from_api(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "provider_unavailable",
            "no identity provider is configured",
        ))
    }

    /// Add the `loginUrl` hint (only meaningful on 401).
    #[must_use]
    pub fn with_login_url(self, url: impl Into<String>) -> Self {
        self.with_field("loginUrl", serde_json::Value::String(url.into()))
    }

    /// Add a top-level field to the JSON body, e.g. `approval` or `registerUrl`.
    #[must_use]
    pub fn with_field(mut self, key: &'static str, value: serde_json::Value) -> Self {
        self.0.extra.push((key, value));
        self
    }

    /// Delete both cookies in the response.
    #[must_use]
    pub fn clearing(mut self, cookies: &CookieConfig) -> Self {
        self.0.cookies.push(cookies.clear_session());
        self.0.cookies.push(cookies.clear_csrf());
        self
    }

    /// The HTTP status.
    #[must_use]
    pub fn status(&self) -> StatusCode {
        self.0.api.status()
    }

    /// The stable code.
    #[must_use]
    pub fn code(&self) -> &str {
        self.0.api.code()
    }
}

impl From<AuthError> for AuthRejection {
    fn from(e: AuthError) -> Self {
        Self::from_api(e.into())
    }
}

impl From<ApiError> for AuthRejection {
    fn from(api: ApiError) -> Self {
        Self::from_api(api)
    }
}

impl IntoResponse for AuthRejection {
    fn into_response(self) -> Response {
        let Inner {
            api,
            extra,
            cookies,
        } = *self.0;
        let rendered = api.render();
        let body = if extra.is_empty() {
            rendered.body
        } else {
            match serde_json::from_str::<serde_json::Value>(&rendered.body) {
                Ok(serde_json::Value::Object(mut map)) => {
                    for (key, value) in extra {
                        map.insert(key.to_owned(), value);
                    }
                    serde_json::Value::Object(map).to_string()
                }
                _ => rendered.body,
            }
        };
        let mut response = (
            rendered.status,
            [
                (CONTENT_TYPE, rendered.content_type),
                (CACHE_CONTROL, "no-store"),
            ],
            body,
        )
            .into_response();
        for cookie in cookies {
            response.headers_mut().append(SET_COOKIE, cookie);
        }
        if let Some(id) = rendered.request_id {
            response.extensions_mut().insert(RequestId(id));
        }
        response
    }
}
