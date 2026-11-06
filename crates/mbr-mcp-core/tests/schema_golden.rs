//! Contract `formatting.md` "Schema compaction": the raw dockerops `tools/list` compacts to
//! exactly what dockerops ships, plus hand-written cases.
#![allow(clippy::unwrap_used, clippy::expect_used)]
// rmcp tool fns and `#[tool_handler]` expansions take `&self`, return `Result` and are `async`.
#![allow(
    clippy::unused_self,
    clippy::unnecessary_wraps,
    clippy::unused_async_trait_impl
)]

use mbr_mcp_core::schema::{compact, compact_value};
use rmcp::{
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{CallToolResult, ErrorData},
    tool, tool_router,
};
use serde_json::{Value, json};

fn fixture(name: &str) -> Value {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn raw_dockerops_tools_compact_to_the_shipped_list() {
    let mut raw = fixture("dockerops-tools.raw.json");
    let shipped = fixture("dockerops-tools.json");
    assert_ne!(
        raw, shipped,
        "the raw fixture must differ, or this test proves nothing"
    );
    compact_value(&mut raw);
    // Compare values, not pretty strings: the workspace unifies `serde_json/preserve_order`,
    // so key order depends on the feature set the test is built with. Order is not part of
    // the contract; content is.
    assert!(
        raw == shipped,
        "compacted raw fixture differs from the shipped list:\n{}",
        serde_json::to_string_pretty(&raw).unwrap()
    );
}

#[test]
fn hand_written_cases() {
    let mut schema = json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "Params",
        "description": "kept",
        "properties": {
            "a": {"default": null, "type": ["string", "null"]},
            "b": {"default": false, "type": "boolean"},
            "c": {"default": [], "type": "array", "items": {"format": "uint64", "minimum": 0, "type": "integer"}},
            "d": {"default": 0, "type": "integer", "format": "int64", "minimum": 1},
            "e": {"default": "", "type": ["string", "integer"]},
            "f": {"default": true, "anyOf": [{"$ref": "#/$defs/X"}, {"type": "null"}]},
            "g": {"default": {}, "type": "object"}
        },
        "$defs": {"X": {"type": ["integer", "null"], "format": "uint32", "minimum": 0}},
        "definitions": {"Y": {"type": ["null", "boolean"], "default": null}}
    });
    compact_value(&mut schema);
    assert_eq!(
        schema,
        json!({
            "title": "Params",
            "description": "kept",
            "properties": {
                "a": {"type": "string"},
                "b": {"type": "boolean"},
                "c": {"type": "array", "items": {"type": "integer"}},
                "d": {"default": 0, "type": "integer", "format": "int64", "minimum": 1},
                "e": {"default": "", "type": ["string", "integer"]},
                "f": {"default": true, "anyOf": [{"$ref": "#/$defs/X"}, {"type": "null"}]},
                "g": {"default": {}, "type": "object"}
            },
            "$defs": {"X": {"type": "integer"}},
            "definitions": {"Y": {"type": "boolean"}}
        })
    );
}

#[derive(Debug, Default, serde::Deserialize, schemars::JsonSchema)]
#[allow(dead_code)]
struct P {
    /// How many.
    count: Option<u32>,
}

#[derive(Clone)]
struct S;

#[tool_router]
impl S {
    #[tool(description = "t")]
    fn t(&self, Parameters(_p): Parameters<P>) -> Result<CallToolResult, ErrorData> {
        Ok(CallToolResult::success(vec![]))
    }
}

#[test]
fn compact_rewrites_every_route_in_a_router() {
    let router: ToolRouter<S> = compact(S::tool_router());
    let schema = Value::Object(router.list_all()[0].input_schema.as_ref().clone());
    assert!(schema.get("$schema").is_none());
    assert_eq!(
        schema["properties"]["count"],
        json!({"description": "How many.", "type": "integer"})
    );
}
