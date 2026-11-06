//! Smaller tool input schemas.
//!
//! `schemars` output carries noise a model pays for on every `tools/list`: `$schema`,
//! `default: null`, `format: "uint64"`, `minimum: 0` on unsigned integers and
//! `type: ["T", "null"]` for every `Option`. Dropping these loses nothing a client validates
//! against in practice (`serde` still enforces the types), and keeps descriptions and titles.

use std::sync::Arc;

use rmcp::handler::server::router::tool::ToolRouter;
use serde_json::Value;

/// Compacts every tool's input schema in `router`; see [`compact_value`].
#[must_use]
pub fn compact<S>(mut router: ToolRouter<S>) -> ToolRouter<S> {
    for route in router.map.values_mut() {
        let mut schema = Value::Object(route.attr.input_schema.as_ref().clone());
        compact_value(&mut schema);
        if let Value::Object(map) = schema {
            route.attr.input_schema = Arc::new(map);
        }
    }
    router
}

/// Removes `$schema`; `default` of `null`, `false` or `[]`; `format` starting `uint`;
/// `minimum: 0`; and collapses a two-element `type` containing `"null"` to the other type.
/// Recurses through every object and array.
pub fn compact_value(node: &mut Value) {
    match node {
        Value::Object(map) => {
            map.remove("$schema");
            if map.get("default").is_some_and(|d| {
                d.is_null() || d == &Value::Bool(false) || d.as_array().is_some_and(Vec::is_empty)
            }) {
                map.remove("default");
            }
            if map
                .get("format")
                .and_then(Value::as_str)
                .is_some_and(|f| f.starts_with("uint"))
            {
                map.remove("format");
            }
            if map.get("minimum").and_then(Value::as_u64) == Some(0) {
                map.remove("minimum");
            }
            if let Some(Value::Array(types)) = map.get("type")
                && types.len() == 2
                && types.iter().any(|t| t == "null")
                && let Some(other) = types.iter().find(|t| *t != "null").cloned()
            {
                map.insert("type".into(), other);
            }
            map.values_mut().for_each(compact_value);
        }
        Value::Array(items) => items.iter_mut().for_each(compact_value),
        _ => {}
    }
}
