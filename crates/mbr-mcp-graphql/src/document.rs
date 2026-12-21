//! The GraphQL operation for a call, with the arguments as variables (research R6).

use serde_json::{Map, Value};

use crate::error::CallError;
use crate::surface::{GraphQlTool, Shape};

fn check(tool: &GraphQlTool, args: &Map<String, Value>) -> Result<(), CallError> {
    let invalid = |name: &str, reason: &str| CallError::InvalidArgument {
        name: name.to_owned(),
        reason: reason.to_owned(),
    };
    for name in args.keys() {
        if !tool.arguments.iter().any(|a| &a.name == name) {
            return Err(invalid(name, "is not an argument of this tool"));
        }
    }
    for spec in &tool.arguments {
        let value = args.get(&spec.name);
        match value {
            None if spec.required => return Err(invalid(&spec.name, "is required")),
            Some(Value::Null) if spec.non_null => return Err(invalid(&spec.name, "can't be null")),
            None | Some(Value::Null) => {}
            Some(v) => {
                let ok = match &spec.shape {
                    Shape::Int => v.as_i64().is_some_and(|n| i32::try_from(n).is_ok()),
                    Shape::Float => v.is_number(),
                    Shape::Text => v.is_string(),
                    Shape::Boolean => v.is_boolean(),
                    Shape::Enum(values) => {
                        v.as_str().is_some_and(|s| values.iter().any(|e| e == s))
                    }
                    Shape::Object => v.is_object(),
                    Shape::List | Shape::Any => true,
                };
                if !ok {
                    let want = match &spec.shape {
                        Shape::Enum(values) => format!("must be one of {}", values.join(", ")),
                        _ => format!("must be a {}", spec.graphql_type.trim_end_matches('!')),
                    };
                    return Err(invalid(&spec.name, &want));
                }
            }
        }
    }
    Ok(())
}

fn pascal(field: &str) -> String {
    let mut c = field.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// The operation text and variables for calling `tool` with `args`.
///
/// # Errors
/// An unknown, missing, null or mistyped argument, before anything runs.
pub(crate) fn build(
    tool: &GraphQlTool,
    args: &Map<String, Value>,
) -> Result<(String, Map<String, Value>), CallError> {
    check(tool, args)?;
    let supplied: Vec<_> = tool
        .arguments
        .iter()
        .filter(|a| args.contains_key(&a.name))
        .collect();
    let mut doc = format!("{} {}", tool.operation.keyword(), pascal(&tool.field));
    if !supplied.is_empty() {
        let decls: Vec<String> = supplied
            .iter()
            .map(|a| format!("${}: {}", a.name, a.graphql_type))
            .collect();
        doc.push('(');
        doc.push_str(&decls.join(", "));
        doc.push(')');
    }
    doc.push_str(" { ");
    doc.push_str(&tool.field);
    if !supplied.is_empty() {
        let uses: Vec<String> = supplied
            .iter()
            .map(|a| format!("{0}: ${0}", a.name))
            .collect();
        doc.push('(');
        doc.push_str(&uses.join(", "));
        doc.push(')');
    }
    if !tool.selection.is_empty() {
        doc.push_str(" { ");
        doc.push_str(&tool.selection);
        doc.push_str(" }");
    }
    doc.push_str(" }");
    Ok((doc, args.clone()))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use serde_json::{Map, json};

    use super::build;
    use crate::McpSurface;

    const SDL: &str = r#"
        directive @mcp(scope: String!, writes: String) on FIELD_DEFINITION
        enum Kind { MYTH HISTORY }
        type Entry { id: ID! title: String! }
        type Query {
          searchLore(text: String!, limit: Int = 10, kind: Kind): [Entry!]! @mcp(scope: "lore:read")
          count: Int! @mcp(scope: "lore:read")
        }
    "#;

    fn args(v: &serde_json::Value) -> Map<String, serde_json::Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn documents() {
        let s = McpSurface::from_sdl(SDL).unwrap();
        let (doc, vars) = build(
            s.tool("search_lore").unwrap(),
            &args(&json!({"text": "dragon"})),
        )
        .unwrap();
        assert_eq!(
            doc,
            "query SearchLore($text: String!) { searchLore(text: $text) { id title } }"
        );
        assert_eq!(vars["text"], "dragon");
        let (doc, _) = build(s.tool("count").unwrap(), &Map::new()).unwrap();
        assert_eq!(doc, "query Count { count }");
    }

    #[test]
    fn refusals_name_the_argument() {
        let s = McpSurface::from_sdl(SDL).unwrap();
        let t = s.tool("search_lore").unwrap();
        for (a, reason) in [
            (json!({}), "argument `text`: is required"),
            (
                json!({"text": "x", "nope": 1}),
                "argument `nope`: is not an argument of this tool",
            ),
            (json!({"text": null}), "argument `text`: can't be null"),
            (
                json!({"text": "x", "limit": "ten"}),
                "argument `limit`: must be a Int",
            ),
            (
                json!({"text": "x", "kind": "POEM"}),
                "argument `kind`: must be one of MYTH, HISTORY",
            ),
        ] {
            assert_eq!(build(t, &args(&a)).unwrap_err().to_string(), reason);
        }
    }
}
