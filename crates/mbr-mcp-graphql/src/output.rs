//! From an [`ExecResult`] to a tool result, cut to the byte budget (data-model, `ExecResult`).

use mbr_mcp_core::budget::Budget;
use rmcp::model::{CallToolResult, ContentBlock};
use serde_json::Value;

use crate::executor::ExecResult;
use crate::surface::GraphQlTool;

/// The field's value, as text that fits in `limit` bytes, with the budget footer when cut, and
/// whether it was cut.
fn data_text(value: &Value, limit: usize) -> (String, bool) {
    let mut budget = Budget::new(limit);
    let mut text = match value {
        Value::Array(items) => {
            let mut kept = Vec::new();
            for item in items {
                let s = item.to_string();
                if budget.try_spend(s.len() + 1) {
                    kept.push(s);
                }
            }
            format!("[{}]", kept.join(","))
        }
        other => {
            let s = other.to_string();
            if budget.try_spend_str(&s) {
                s
            } else {
                format!(
                    "The result is {} bytes, over the {limit}-byte budget.",
                    s.len()
                )
            }
        }
    };
    let footer = budget.footer();
    let cut = footer.is_some();
    if let Some(footer) = footer {
        text.push('\n');
        text.push_str(&footer);
    }
    (text, cut)
}

fn messages(result: &ExecResult) -> String {
    result
        .errors
        .iter()
        .map(|e| {
            if e.path.is_empty() {
                e.message.clone()
            } else {
                let path: Vec<String> = e
                    .path
                    .iter()
                    .map(|p| p.as_str().map_or_else(|| p.to_string(), str::to_owned))
                    .collect();
                format!("{} (at {})", e.message, path.join("."))
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The tool result, and its size in bytes (for the span).
pub(crate) fn to_result(
    tool: &GraphQlTool,
    result: &ExecResult,
    limit: usize,
) -> (CallToolResult, usize) {
    let field = result
        .data
        .as_ref()
        .and_then(|d| d.get(&tool.field))
        .filter(|v| !v.is_null() || result.errors.is_empty());
    let (text, structured) = match (field, result.errors.is_empty()) {
        (Some(v), true) => {
            let (text, cut) = data_text(v, limit);
            (text, (!cut && v.is_object()).then(|| v.clone()))
        }
        (None, true) => ("null".to_owned(), None),
        (Some(v), false) => (
            format!("{}\n\nErrors:\n{}", data_text(v, limit).0, messages(result)),
            None,
        ),
        (None, false) => (messages(result), None),
    };
    let size = text.len();
    let content = vec![ContentBlock::text(text)];
    let mut out = if result.errors.is_empty() {
        CallToolResult::success(content)
    } else {
        CallToolResult::error(content)
    };
    out.structured_content = structured;
    (out, size)
}
