//! Error mapping for the load-shed / concurrency / rate-limit / timeout group.

use axum::BoxError;
use axum::response::{IntoResponse as _, Response};
use http::{HeaderValue, Method, StatusCode, Uri};
use mbr_errors::ApiError;

use crate::HardeningError;

/// `tracing` target of the warning emitted for every shed or timed-out request.
pub const TARGET: &str = "mbr_server_layers::overload";

/// Problem code for a 503 from the load shedder.
pub const OVERLOADED: &str = "overloaded";
/// Problem code for a timeout.
pub const REQUEST_TIMEOUT: &str = "request_timeout";

/// `Retry-After` seconds sent with the 503.
pub const RETRY_AFTER_SECS: u16 = 2;

/// Accepts only the statuses a timeout may answer with: 408, 503 or 504.
///
/// # Errors
/// [`HardeningError::InvalidTimeoutStatus`] otherwise.
pub fn validate_timeout_status(status: StatusCode) -> Result<StatusCode, HardeningError> {
    match status {
        StatusCode::REQUEST_TIMEOUT
        | StatusCode::SERVICE_UNAVAILABLE
        | StatusCode::GATEWAY_TIMEOUT => Ok(status),
        other => Err(HardeningError::InvalidTimeoutStatus {
            status: other.as_u16(),
        }),
    }
}

/// The error → response mapping used by [`Hardening::apply`](crate::Hardening::apply).
///
/// `Overloaded` becomes 503 with `Retry-After`, `Elapsed` becomes `timeout_status`, anything
/// else a 500; each is logged once at `warn` under [`TARGET`].
pub fn handler(
    timeout_status: StatusCode,
) -> impl Fn(Method, Uri, BoxError) -> std::future::Ready<Response> + Clone + Send + Sync + 'static
{
    move |method, uri, err| std::future::ready(map_error(timeout_status, &method, &uri, &err))
}

/// Map one group error to its response. Public so a custom stack can reuse the policy.
#[must_use]
pub fn map_error(
    timeout_status: StatusCode,
    method: &Method,
    uri: &Uri,
    err: &BoxError,
) -> Response {
    let path = uri.path();
    if err.is::<tower::load_shed::error::Overloaded>() {
        tracing::warn!(target: TARGET, status = 503, %method, path, "request shed: concurrency limit reached");
        let mut response = ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            OVERLOADED,
            "the server is overloaded; retry shortly",
        )
        .into_response();
        response.headers_mut().insert(
            http::header::RETRY_AFTER,
            HeaderValue::from(RETRY_AFTER_SECS),
        );
        return response;
    }
    if err.is::<tower::timeout::error::Elapsed>() {
        tracing::warn!(target: TARGET, status = timeout_status.as_u16(), %method, path, "request timed out");
        return ApiError::new(
            timeout_status,
            REQUEST_TIMEOUT,
            "the request did not complete in time",
        )
        .into_response();
    }
    tracing::warn!(target: TARGET, status = 500, %method, path, error = %err, "request failed in the middleware stack");
    ApiError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal_error",
        "internal server error",
    )
    .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_three_statuses_are_accepted() {
        for ok in [408u16, 503, 504] {
            let status = StatusCode::from_u16(ok).unwrap_or_else(|e| panic!("{e}"));
            assert_eq!(validate_timeout_status(status).ok(), Some(status));
        }
        let err = validate_timeout_status(StatusCode::BAD_REQUEST).err();
        assert!(matches!(
            err,
            Some(HardeningError::InvalidTimeoutStatus { status: 400 })
        ));
    }

    #[test]
    fn maps_each_error_kind() {
        let method = Method::GET;
        let uri: Uri = "/x".parse().unwrap_or_else(|e| panic!("{e}"));
        let shed = map_error(
            StatusCode::REQUEST_TIMEOUT,
            &method,
            &uri,
            &(Box::new(tower::load_shed::error::Overloaded::new()) as BoxError),
        );
        assert_eq!(shed.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(shed.headers()[http::header::RETRY_AFTER], "2");
        let timed = map_error(
            StatusCode::GATEWAY_TIMEOUT,
            &method,
            &uri,
            &(Box::new(tower::timeout::error::Elapsed::new()) as BoxError),
        );
        assert_eq!(timed.status(), StatusCode::GATEWAY_TIMEOUT);
        let other = map_error(
            StatusCode::REQUEST_TIMEOUT,
            &method,
            &uri,
            &(Box::new(std::io::Error::other("boom")) as BoxError),
        );
        assert_eq!(other.status(), StatusCode::INTERNAL_SERVER_ERROR);
    }
}
