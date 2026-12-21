//! US3: callers see and call only the tools their scopes allow.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "fixtures/lore.rs"]
mod lore;

use std::collections::HashSet;

use mbr_mcp_graphql::{CallError, GraphQlToolServer, McpSurface, SchemaExecutor, ScopeFilter};
use serde_json::{Map, json};

#[derive(Clone)]
struct Scopes(HashSet<String>);

fn parts(scopes: &[&str]) -> http::request::Parts {
    let mut req = http::Request::new(());
    req.extensions_mut()
        .insert(Scopes(scopes.iter().map(|s| (*s).to_owned()).collect()));
    req.into_parts().0
}

type Server = GraphQlToolServer<
    SchemaExecutor<lore::Query, lore::Mutation, async_graphql::EmptySubscription>,
>;

fn server_and_calls() -> (Server, std::sync::Arc<lore::Calls>) {
    let (schema, calls) = lore::schema();
    let s = GraphQlToolServer::new(
        McpSurface::from_schema(&schema).unwrap(),
        SchemaExecutor::new(schema),
    )
    .filter(ScopeFilter::new(|p: &http::request::Parts| {
        p.extensions.get::<Scopes>().map(|s| s.0.clone())
    }));
    (s, calls)
}

fn server() -> Server {
    server_and_calls().0
}

fn names(
    server: &GraphQlToolServer<impl mbr_mcp_graphql::ToolExecutor>,
    p: Option<&http::request::Parts>,
) -> Vec<String> {
    server
        .visible(p)
        .into_iter()
        .map(|t| t.name.clone())
        .collect()
}

#[test]
fn visibility_follows_scopes() {
    let s = server();
    assert_eq!(
        names(&s, Some(&parts(&["lore:read"]))),
        ["search_lore", "entry", "node", "feed"]
    );
    assert_eq!(names(&s, Some(&parts(&["lore:write"]))), ["write_lore"]);
    assert_eq!(
        names(&s, Some(&parts(&["lore:read", "lore:write", "vault:read"]))).len(),
        6
    );
    assert_eq!(names(&s, Some(&parts(&[]))), Vec::<String>::new());
    assert_eq!(
        names(&s, None),
        Vec::<String>::new(),
        "stdio has no caller, so nothing is visible"
    );
}

#[tokio::test]
async fn hidden_tools_look_unknown() {
    let (s, calls) = server_and_calls();
    let reader = parts(&["lore:read"]);
    let args = json!({"entry": {"title": "x"}})
        .as_object()
        .unwrap()
        .clone();
    let hidden = s
        .call("write_lore", &args, Some(&reader))
        .await
        .unwrap_err();
    let missing = s
        .call("no_such_tool", &Map::new(), Some(&reader))
        .await
        .unwrap_err();
    assert_eq!(calls.total(), 0, "the hidden mutation never ran");
    assert_eq!(hidden, CallError::UnknownTool("write_lore".into()));
    assert_eq!(
        hidden.to_string().replace("write_lore", "X"),
        missing.to_string().replace("no_such_tool", "X")
    );
    let ok = s.call("feed", &Map::new(), Some(&reader)).await.unwrap();
    assert_eq!(ok.is_error, Some(false));
}

#[test]
fn allow_all_is_the_default() {
    let (schema, _) = lore::schema();
    let s = GraphQlToolServer::new(
        McpSurface::from_schema(&schema).unwrap(),
        SchemaExecutor::new(schema),
    );
    assert_eq!(s.visible(None).len(), 6);
}
