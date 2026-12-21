//! FR-012: no argument value, variable or result reaches spans or events.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "fixtures/lore.rs"]
mod lore;

use mbr_mcp_graphql::{GraphQlToolServer, McpSurface, SchemaExecutor, ScopeFilter};
use serde_json::{Map, Value, json};

fn args(v: &Value) -> Map<String, Value> {
    v.as_object().unwrap().clone()
}

#[tokio::test]
async fn calls_record_no_values() {
    let capture = mbr_auth_testkit::capture_spans();
    let (schema, _) = lore::schema();
    let surface = McpSurface::from_schema(&schema).unwrap();
    let open = GraphQlToolServer::new(surface.clone(), SchemaExecutor::new(schema.clone()));
    let closed = GraphQlToolServer::new(surface, SchemaExecutor::new(schema))
        .filter(ScopeFilter::new(|_: &http::request::Parts| None));

    let secret = "5ecret-dragon-91";
    let res = open
        .call(
            "write_lore",
            &args(&json!({"entry": {"title": secret}})),
            None,
        )
        .await
        .unwrap();
    assert!(
        res.content[0].as_text().unwrap().text.contains(secret),
        "the result echoes it"
    );
    let res = open
        .call("entry", &args(&json!({"id": "error"})), None)
        .await
        .unwrap();
    assert_eq!(res.is_error, Some(true));
    let _ = open
        .call(
            "search_lore",
            &args(&json!({"text": secret, "limit": "x"})),
            None,
        )
        .await;
    let req = http::Request::new(()).into_parts().0;
    let _ = closed
        .call("search_lore", &args(&json!({"text": secret})), Some(&req))
        .await;

    assert_eq!(capture.spans_named("mcp.graphql.call").len(), 4);
    for value in [secret, "Ana", "The Dragon of Vel", "the archive is closed"] {
        capture.assert_absent(value);
    }
}
