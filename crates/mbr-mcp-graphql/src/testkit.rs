//! For a service's own tests: a tool's result equals the GraphQL request's (SC-003).

use async_graphql::{ObjectType, Request, Schema, SubscriptionType, Variables};
use serde_json::Value;

use crate::{GraphQlToolServer, ToolExecutor};

/// Run tool `name` with `arguments` through `server`, and the same operation straight through
/// `schema`, and assert the field's data is equal.
///
/// # Panics
/// If the tool call is refused, either side reports errors, the tool's output was cut, or the
/// data differ.
pub async fn assert_tool_matches_request<E, Q, M, S>(
    server: &GraphQlToolServer<E>,
    schema: &Schema<Q, M, S>,
    name: &str,
    arguments: Value,
) where
    E: ToolExecutor,
    Q: ObjectType + 'static,
    M: ObjectType + 'static,
    S: SubscriptionType + 'static,
{
    let Value::Object(args) = arguments else {
        panic!("arguments must be a JSON object");
    };
    let tool = server
        .surface()
        .tool(name)
        .unwrap_or_else(|| panic!("no tool `{name}`"));
    let (doc, vars) = match crate::document::build(tool, &args) {
        Ok(built) => built,
        Err(e) => panic!("{e}"),
    };
    let res = server
        .call(name, &args, None)
        .await
        .unwrap_or_else(|e| panic!("the tool call was refused: {e}"));
    assert_ne!(
        res.is_error,
        Some(true),
        "the tool reported an error: {res:?}"
    );
    let text = res
        .content
        .first()
        .and_then(|c| c.as_text())
        .map_or_else(String::new, |t| t.text.clone());
    let from_tool: Value = serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("the tool's output is not JSON ({e}); was it cut?\n{text}"));
    let direct = schema
        .execute(Request::new(doc.clone()).variables(Variables::from_json(Value::Object(vars))))
        .await;
    assert!(
        direct.errors.is_empty(),
        "the request failed: {:?}",
        direct.errors
    );
    let data = direct.data.into_json().unwrap_or(Value::Null);
    assert_eq!(
        from_tool, data[&tool.field],
        "tool `{name}` and the request `{doc}` returned different data"
    );
}
