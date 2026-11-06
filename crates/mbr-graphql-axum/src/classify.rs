//! Give every error in a response an upper-case `extensions.code` and hide unclassified ones.

use async_graphql::{Response, ServerError, Value};
use mbr_errors::RequestId;

const DEPTH: &str = "Query is nested too deep.";
const COMPLEXITY: &str = "Query is too complex.";

/// Classify every error in `resp`.
///
/// - an existing `extensions.code` (from `ApiError`) is upper-cased;
/// - the depth / complexity limit errors become `QUERY_TOO_DEEP` / `QUERY_TOO_COMPLEX`;
/// - with introspection off, the `__schema` / `__type` refusal becomes `INTROSPECTION_DISABLED`;
/// - other errors without a path (parse and validation) become `BAD_REQUEST`, message kept;
/// - anything else is logged once as `graphql.internal_error` and replaced by
///   `"internal error"` / `INTERNAL`.
///
/// `requestId` is added when `request_id` is known.
pub(crate) fn finish(
    mut resp: Response,
    request_id: Option<&RequestId>,
    introspection: bool,
) -> Response {
    for err in &mut resp.errors {
        classify_one(err, request_id, introspection);
    }
    resp
}

fn classify_one(err: &mut ServerError, request_id: Option<&RequestId>, introspection: bool) {
    let existing = err
        .extensions
        .as_ref()
        .and_then(|e| e.get("code"))
        .and_then(|v| match v {
            Value::String(s) => Some(s.to_ascii_uppercase()),
            _ => None,
        });
    let code = if let Some(code) = existing {
        code
    } else if err.path.is_empty() && err.message == DEPTH {
        "QUERY_TOO_DEEP".to_owned()
    } else if err.path.is_empty() && err.message == COMPLEXITY {
        "QUERY_TOO_COMPLEX".to_owned()
    } else if !introspection && err.path.is_empty() && is_introspection_refusal(&err.message) {
        "INTROSPECTION_DISABLED".to_owned()
    } else if err.path.is_empty() {
        "BAD_REQUEST".to_owned()
    } else {
        tracing::error!(
            target: "mbr_graphql_axum",
            request_id = request_id.map(RequestId::as_str),
            error = %err.message,
            "graphql.internal_error"
        );
        "internal error".clone_into(&mut err.message);
        "INTERNAL".to_owned()
    };
    let ext = err.extensions.get_or_insert_with(Default::default);
    ext.set("code", code);
    if let Some(id) = request_id
        && ext.get("requestId").is_none()
    {
        ext.set("requestId", id.as_str());
    }
}

fn is_introspection_refusal(message: &str) -> bool {
    message == crate::introspection::MESSAGE
}
