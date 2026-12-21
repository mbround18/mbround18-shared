//! US2: calls run the same operation as the API and map results, errors and budgets.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "fixtures/lore.rs"]
mod lore;

use mbr_mcp_graphql::testkit::assert_tool_matches_request;
use mbr_mcp_graphql::{
    CallError, ExecResult, FnExecutor, GraphQlError, GraphQlToolServer, McpSurface, SchemaExecutor,
};
use rmcp::model::CallToolRequestParams;
use serde_json::{Map, Value, json};

fn server() -> (
    GraphQlToolServer<
        SchemaExecutor<lore::Query, lore::Mutation, async_graphql::EmptySubscription>,
    >,
    lore::LoreSchema,
    std::sync::Arc<lore::Calls>,
) {
    let (schema, calls) = lore::schema();
    let surface = McpSurface::from_schema(&schema).unwrap();
    (
        GraphQlToolServer::new(surface, SchemaExecutor::new(schema.clone())),
        schema,
        calls,
    )
}

fn args(v: &Value) -> Map<String, Value> {
    v.as_object().unwrap().clone()
}

fn text(res: &rmcp::model::CallToolResult) -> String {
    res.content[0].as_text().unwrap().text.clone()
}

#[tokio::test]
async fn tools_return_what_the_request_returns() {
    let (server, schema, _) = server();
    for (name, a) in [
        ("search_lore", json!({"text": "dragon"})),
        (
            "search_lore",
            json!({"text": "dragon", "limit": 1, "kind": "MYTH"}),
        ),
        ("entry", json!({"id": "2"})),
        ("node", json!({"id": "1"})),
        ("feed", json!({})),
        ("opaque", json!({})),
        (
            "write_lore",
            json!({"entry": {"title": "New", "tags": ["a"], "at": "2026-12-21T00:00:00Z", "parent": {"title": "Old"}}}),
        ),
    ] {
        assert_tool_matches_request(&server, &schema, name, a).await;
    }
}

#[tokio::test]
async fn bad_arguments_are_refused_before_anything_runs() {
    let (server, _, calls) = server();
    for (a, want) in [
        (json!({}), "argument `text`: is required"),
        (json!({"text": 3}), "argument `text`: must be a String"),
        (
            json!({"text": "x", "extra": true}),
            "argument `extra`: is not an argument of this tool",
        ),
        (
            json!({"text": "x", "limit": 1.5}),
            "argument `limit`: must be a Int",
        ),
    ] {
        let err = server
            .call("search_lore", &args(&a), None)
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), want);
    }
    assert_eq!(
        server.call("nope", &Map::new(), None).await.unwrap_err(),
        CallError::UnknownTool("nope".into())
    );
    assert_eq!(calls.total(), 0, "no resolver ran");
}

#[tokio::test]
async fn selections_skip_fields_that_need_arguments() {
    let (server, _, _) = server();
    let res = server
        .call("entry", &args(&json!({"id": "1"})), None)
        .await
        .unwrap();
    let out: Value = serde_json::from_str(&text(&res)).unwrap();
    assert_eq!(out["author"], json!({"name": "Ana", "joined": 2019}));
    assert!(out.get("related").is_none(), "{out}");
    assert_eq!(
        res.structured_content,
        Some(out),
        "an object that fits is also structured"
    );
    let res = server.call("opaque", &Map::new(), None).await.unwrap();
    assert_eq!(text(&res), r#"{"__typename":"Locked"}"#);
}

#[tokio::test]
async fn an_object_over_budget_is_a_notice() {
    let (schema, _) = lore::schema();
    let server = GraphQlToolServer::new(
        McpSurface::from_schema(&schema).unwrap(),
        SchemaExecutor::new(schema),
    )
    .max_bytes(20);
    let res = server
        .call("entry", &args(&json!({"id": "1"})), None)
        .await
        .unwrap();
    let out = text(&res);
    assert!(out.starts_with("The result is "), "{out}");
    assert!(
        out.ends_with("[1 skipped: raise max_bytes or narrow the request]"),
        "{out}"
    );
    assert_eq!(res.structured_content, None);
}

#[tokio::test]
async fn graphql_errors_are_error_results() {
    let (server, _, _) = server();
    let res = server
        .call("entry", &args(&json!({"id": "error"})), None)
        .await
        .unwrap();
    assert_eq!(res.is_error, Some(true));
    assert_eq!(text(&res), "the archive is closed (at entry)");
}

#[tokio::test]
async fn data_with_errors_keeps_both() {
    let surface =
        McpSurface::from_sdl(r#"type E { a: Int } type Query { list: [E] @mcp(scope: "x") }"#)
            .unwrap();
    let server = GraphQlToolServer::new(
        surface,
        FnExecutor(|_call: mbr_mcp_graphql::ToolCall<'_>| ExecResult {
            data: Some(json!({"list": [{"a": 1}, null]})),
            errors: vec![GraphQlError {
                message: "item 1 failed".into(),
                path: vec![json!("list"), json!(1)],
            }],
        }),
    );
    let res = server.call("list", &Map::new(), None).await.unwrap();
    assert_eq!(res.is_error, Some(true));
    assert_eq!(
        text(&res),
        "[{\"a\":1},null]\n\nErrors:\nitem 1 failed (at list.1)"
    );
}

#[tokio::test]
async fn output_is_cut_to_the_budget_with_the_footer() {
    let surface =
        McpSurface::from_sdl(r#"type Query { many: [String!]! @mcp(scope: "x") }"#).unwrap();
    let items: Vec<String> = (0..100).map(|i| format!("item-{i:03}")).collect();
    let server = GraphQlToolServer::new(
        surface,
        FnExecutor(move |_c: mbr_mcp_graphql::ToolCall<'_>| ExecResult {
            data: Some(json!({ "many": items })),
            errors: vec![],
        }),
    )
    .max_bytes(120);
    let res = server.call("many", &Map::new(), None).await.unwrap();
    let out = text(&res);
    assert!(
        out.ends_with("[90 skipped: raise max_bytes or narrow the request]"),
        "{out}"
    );
    assert_eq!(res.is_error, Some(false));
}

#[tokio::test]
async fn the_documents_use_variables() {
    let surface = McpSurface::from_schema(&lore::schema().0).unwrap();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = std::sync::Arc::clone(&seen);
    let server = GraphQlToolServer::new(
        surface,
        FnExecutor(move |c: mbr_mcp_graphql::ToolCall<'_>| {
            log.lock()
                .unwrap()
                .push((c.document.to_owned(), c.variables.clone()));
            ExecResult::default()
        }),
    );
    server
        .call(
            "write_lore",
            &args(&json!({"entry": {"title": "x\" } evil"}})),
            None,
        )
        .await
        .unwrap();
    let (doc, vars) = seen.lock().unwrap().remove(0);
    assert_eq!(
        doc,
        "mutation WriteLore($entry: NewEntry!) { writeLore(entry: $entry) { id title kind author { name joined } } }"
    );
    assert_eq!(vars["entry"]["title"], "x\" } evil");
}

#[tokio::test]
async fn over_mcp() {
    let (server, _, _) = server();
    let (client, _task) = mbr_mcp_testkit::duplex_client(server).await.unwrap();
    let tools = client.list_all_tools().await.unwrap();
    assert_eq!(tools.len(), 6);
    let res = client
        .call_tool(
            CallToolRequestParams::new("search_lore")
                .with_arguments(args(&json!({"text": "ashford"}))),
        )
        .await
        .unwrap();
    let out: Value = serde_json::from_str(&text(&res)).unwrap();
    assert_eq!(out[0]["title"], "Founding of Ashford");
    let err = client
        .call_tool(CallToolRequestParams::new("search_lore").with_arguments(Map::new()))
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("argument `text`: is required"),
        "{err}"
    );
    client.cancel().await.unwrap();
}
