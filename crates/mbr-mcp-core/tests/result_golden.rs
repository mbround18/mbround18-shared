//! Contract `formatting.md` "Result helpers": the exact JSON a client receives.
//!
//! rmcp 3.8 adds `resultType` for peers at protocol 2026-07-28 and strips it for older ones;
//! the goldens model the 2025-06-18 wire, so it is cleared before serialising.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_mcp_core::{
    Error,
    result::{Rendered, failed, internal, respond, with_structured},
};
use rmcp::model::{CallToolResult, ResultType};
use serde_json::{Value, json};

fn wire(mut result: CallToolResult) -> String {
    assert_eq!(result.result_type, Some(ResultType::COMPLETE));
    result.result_type = None;
    serde_json::to_string(&result).unwrap()
}

struct Out;

impl Rendered for Out {
    fn text(&self) -> String {
        "ok".into()
    }
    fn structured(&self) -> Option<Value> {
        Some(json!({"a": 1}))
    }
}

#[test]
fn failed_is_an_error_result_with_the_text() {
    assert_eq!(
        wire(failed("no such container: web")),
        r#"{"content":[{"type":"text","text":"no such container: web"}],"isError":true}"#
    );
}

#[test]
fn with_structured_carries_both_forms_and_an_explicit_is_error_false() {
    assert_eq!(
        wire(with_structured("2 containers".into(), &json!({"count": 2}))),
        r#"{"content":[{"type":"text","text":"2 containers"}],"structuredContent":{"count":2},"isError":false}"#
    );
}

#[test]
fn respond_ok_matches_with_structured() {
    let ok = respond::<Out, Error>(Ok(Out)).unwrap();
    assert_eq!(
        wire(ok),
        wire(with_structured("ok".into(), &json!({"a": 1})))
    );
}

#[test]
fn respond_err_is_failed_not_a_protocol_error() {
    let err = respond::<Out, Error>(Err(Error::InvalidRequest {
        detail: "bad".into(),
    }))
    .unwrap();
    assert_eq!(
        wire(err),
        r#"{"content":[{"type":"text","text":"bad"}],"isError":true}"#
    );
}

#[test]
fn internal_is_a_json_rpc_internal_error() {
    let e = internal("boom");
    assert_eq!(e.message, "boom");
    assert_eq!(e.code.0, -32603);
}

/// The helpers reproduce what dockerops put on the wire (`fixtures/README.md`).
#[test]
fn helpers_reproduce_the_dockerops_captures() {
    let fixture = |name: &str| {
        std::fs::read_to_string(format!(
            "{}/tests/fixtures/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
        .trim_end()
        .to_owned()
    };
    let refused = "`compose down` stops and removes this project's containers and networks. \
        Re-send with `confirm: true` if that is what you want. `compose stop` stops without \
        removing anything, and `ps` says what would be affected.";
    assert_eq!(wire(failed(refused)), fixture("result-failed.json"));

    let text = "[no containers running; pass `all` to include stopped ones]\n";
    let structured = json!({
        "command": "docker ps --format {{json .}}",
        "containers": [],
        "running": 0,
        "stopped": 0,
        "text": text,
        "total": 0,
    });
    let ours: Value =
        serde_json::from_str(&wire(with_structured(text.into(), &structured))).unwrap();
    let theirs: Value = serde_json::from_str(&fixture("result-with-structured.json")).unwrap();
    assert_eq!(ours, theirs);
}
