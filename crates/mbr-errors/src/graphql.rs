//! GraphQL integration (feature `graphql`): the same codes in `extensions`, and a pass that
//! hides unclassified resolver errors.

use async_graphql::{Error, ErrorExtensions, Response, ServerError, Value};

use crate::{ApiError, request_id};

impl ErrorExtensions for ApiError {
    /// `message` = the user-safe message; `extensions = { code, status, requestId? }`.
    /// Logs the error once, like [`ApiError::render`].
    fn extend(&self) -> Error {
        self.log();
        let id = self
            .request_id
            .clone()
            .or_else(|| request_id::current().map(|id| id.0));
        Error::new(self.message()).extend_with(|_, e| {
            e.set("code", self.code());
            e.set("status", self.status().as_u16());
            if let Some(id) = &id {
                e.set("requestId", id.as_str());
            }
        })
    }
}

/// Hide every error in `resp` that does not already carry `extensions.code`.
///
/// The original message is logged at `ERROR` as `unclassified graphql error` and replaced by
/// `internal server error` with `code = "internal"`, `status = 500` and the current request id
/// when known. Errors that came through [`ErrorExtensions`] pass through unchanged.
#[must_use]
pub fn classify(mut resp: Response) -> Response {
    let id = request_id::current();
    for err in &mut resp.errors {
        if has_code(err) {
            continue;
        }
        tracing::error!(
            target: "mbr_errors",
            error = %err.message,
            error.kind = "graphql",
            code = "internal",
            status = 500_u16,
            request_id = id.as_ref().map(RequestIdStr::as_str),
            "unclassified graphql error"
        );
        "internal server error".clone_into(&mut err.message);
        let ext = err.extensions.get_or_insert_with(Default::default);
        ext.set("code", "internal");
        ext.set("status", 500_u16);
        if let Some(id) = &id {
            ext.set("requestId", id.as_str());
        }
    }
    resp
}

fn has_code(err: &ServerError) -> bool {
    err.extensions
        .as_ref()
        .and_then(|e| e.get("code"))
        .is_some_and(|v| !matches!(v, Value::Null))
}

trait RequestIdStr {
    fn as_str(&self) -> &str;
}
impl RequestIdStr for crate::RequestId {
    fn as_str(&self) -> &str {
        &self.0
    }
}
