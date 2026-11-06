//! Turning a tool's outcome into a `CallToolResult`.
//!
//! A tool failure the client can act on (bad argument, refused verb, failed command) is an
//! `isError` result with readable text; [`internal`] is for protocol-level failures only.

use std::fmt::Display;

use rmcp::{
    ErrorData,
    model::{CallToolResult, ContentBlock},
};
use serde::Serialize;
use serde_json::Value;

/// A tool's successful output: text for the model, optionally the same data as JSON.
pub trait Rendered {
    /// The text content.
    fn text(&self) -> String;
    /// The `structuredContent`, if any.
    fn structured(&self) -> Option<Value> {
        None
    }
}

impl Rendered for String {
    fn text(&self) -> String {
        self.clone()
    }
}

impl Rendered for &str {
    fn text(&self) -> String {
        (*self).to_owned()
    }
}

/// An `isError` result whose text is `err`.
#[must_use]
pub fn failed(err: impl Display) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(err.to_string())])
}

/// A successful result with `text` and `value` as `structuredContent` (omitted if `value`
/// does not serialise).
#[must_use]
pub fn with_structured<T: Serialize + ?Sized>(text: String, value: &T) -> CallToolResult {
    let mut result = CallToolResult::success(vec![ContentBlock::text(text)]);
    result.structured_content = serde_json::to_value(value).ok();
    result
}

/// `Ok(out)` → text plus structured content; `Err(e)` → [`failed`]. Never a protocol error.
///
/// # Errors
///
/// None today; the `Result` matches what `#[tool]` functions return.
pub fn respond<O: Rendered, E: Display>(result: Result<O, E>) -> Result<CallToolResult, ErrorData> {
    Ok(match result {
        Ok(out) => {
            let mut done = CallToolResult::success(vec![ContentBlock::text(out.text())]);
            done.structured_content = out.structured();
            done
        }
        Err(e) => failed(e),
    })
}

/// A JSON-RPC internal error carrying `err`'s message, for failures that are not the tool's.
#[must_use]
pub fn internal(err: impl Display) -> ErrorData {
    ErrorData::internal_error(err.to_string(), None)
}
