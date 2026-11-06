use crate::ApiError;

impl From<serde_json::Error> for ApiError {
    /// 400 `invalid_json`; the parser message is logged at `WARN`, not returned.
    fn from(err: serde_json::Error) -> Self {
        Self::bad_request("invalid_json", "invalid JSON body").with_cause(err)
    }
}
