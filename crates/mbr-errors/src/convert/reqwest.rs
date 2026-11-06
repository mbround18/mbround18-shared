use http::StatusCode;

use crate::ApiError;

impl From<reqwest::Error> for ApiError {
    /// Timeouts → 504 `upstream_timeout`; connection failures → 502 `upstream_unavailable`;
    /// everything else is internal. The upstream URL stays in the log, not the body.
    fn from(err: reqwest::Error) -> Self {
        if err.is_timeout() {
            Self::new(
                StatusCode::GATEWAY_TIMEOUT,
                "upstream_timeout",
                "upstream timed out",
            )
            .with_cause(err)
        } else if err.is_connect() {
            Self::new(
                StatusCode::BAD_GATEWAY,
                "upstream_unavailable",
                "upstream unavailable",
            )
            .with_cause(err)
        } else {
            Self::internal(err)
        }
    }
}
