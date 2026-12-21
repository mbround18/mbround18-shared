//! US1: marked fields become tools with schema-derived descriptions, inputs and selections.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "fixtures/lore.rs"]
mod lore;

use mbr_mcp_graphql::{McpSurface, Operation, Problem, SCOPES_META_KEY, SurfaceError};
use serde_json::json;

fn surface() -> McpSurface {
    McpSurface::from_schema(&lore::schema().0).unwrap()
}

#[test]
fn exactly_the_marked_fields_become_tools() {
    let s = surface();
    let names: Vec<&str> = s.tools().iter().map(|t| t.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "search_lore",
            "entry",
            "node",
            "feed",
            "opaque",
            "write_lore"
        ]
    );
    mbr_mcp_testkit::assert_tool_list_matches_snapshot(
        &s.rmcp_tools(),
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/snapshots/lore-tools.json"
        ),
    );
}

#[test]
fn tools_carry_the_schema_text_scope_and_annotations() {
    let s = surface();
    let search = s.tool("search_lore").unwrap();
    assert_eq!(search.description, "Search lore entries by title.");
    assert_eq!(search.operation, Operation::Query);
    assert_eq!(search.scope, "lore:read");
    let tool = search.to_rmcp();
    assert_eq!(
        tool.annotations.as_ref().unwrap().read_only_hint,
        Some(true)
    );
    assert_eq!(
        tool.meta.as_ref().unwrap().get(SCOPES_META_KEY),
        Some(&json!(["lore:read"]))
    );

    let write = s.tool("write_lore").unwrap();
    assert_eq!(write.operation, Operation::Mutation);
    assert!(
        write.description.ends_with("Writes: a new lore entry"),
        "{}",
        write.description
    );
    assert_eq!(
        write.to_rmcp().annotations.unwrap().read_only_hint,
        Some(false)
    );
}

#[test]
fn input_schemas_follow_the_arguments() {
    let s = surface();
    let input = serde_json::Value::Object(s.tool("search_lore").unwrap().input_schema.clone());
    assert_eq!(input["required"], json!(["text"]));
    assert_eq!(
        input["properties"]["text"]["description"],
        "Words to find in the title"
    );
    assert_eq!(input["properties"]["limit"]["default"], 10);
    assert_eq!(
        input["properties"]["kind"]["enum"],
        json!(["MYTH", "HISTORY"])
    );

    let write = serde_json::Value::Object(s.tool("write_lore").unwrap().input_schema.clone());
    let entry = &write["properties"]["entry"];
    assert_eq!(entry["required"], json!(["title"]));
    assert_eq!(entry["properties"]["at"]["type"], "string");
    // The recursive parent stops instead of looping.
    assert!(
        entry["properties"]["parent"]["description"]
            .as_str()
            .unwrap()
            .contains("nested too deep"),
        "{entry}"
    );
}

#[test]
fn a_new_argument_changes_the_input_schema_with_no_code() {
    let before = r#"
        type Query { count: Int! @mcp(scope: "lore:read") }
    "#;
    let after = r#"
        type Query { count(kind: String): Int! @mcp(scope: "lore:read") }
    "#;
    let a = McpSurface::from_sdl(before).unwrap();
    let b = McpSurface::from_sdl(after).unwrap();
    assert!(
        a.tools()[0]
            .input_schema
            .get("properties")
            .is_none_or(|p| p.as_object().unwrap().is_empty())
    );
    assert_eq!(
        b.tools()[0].input_schema["properties"]["kind"]["type"],
        "string"
    );
}

#[test]
fn default_selections_cover_every_return_shape() {
    let s = surface();
    let sel = |n: &str| s.tool(n).unwrap().selection.clone();
    assert_eq!(sel("search_lore"), "id title kind author { name joined }");
    assert_eq!(sel("node"), "__typename id");
    assert_eq!(sel("feed"), "__typename");
    assert_eq!(sel("opaque"), "__typename");
    assert!(
        s.tool("opaque")
            .unwrap()
            .description
            .contains("returns only the type name")
    );
}

#[test]
fn custom_scalars_can_be_described() {
    let sdl = r#"
        scalar DateTime
        type Query { at(when: DateTime!): Int @mcp(scope: "t") }
    "#;
    let s = McpSurface::builder()
        .scalar("DateTime", json!({"type": "string", "format": "date-time"}))
        .from_sdl(sdl)
        .unwrap();
    assert_eq!(
        s.tools()[0].input_schema["properties"]["when"]["format"],
        "date-time"
    );
}

#[test]
fn every_bad_mark_is_reported_at_once() {
    let sdl = r#"
        scalar Upload
        input Avatar { file: Upload! }
        type Thing { name: String @mcp(scope: "t") }
        type Query {
          a: Int @mcp(scope: "")
          b: Int @mcp(scope: "x", writes: "no")
          fooBar: Int @mcp(scope: "x")
          foo_bar: Int @mcp(scope: "x")
          lost: Missing @mcp(scope: "x")
        }
        type Mutation {
          upload(avatar: Avatar!): Int @mcp(scope: "x")
          long: Int @mcp(scope: "x", writes: "WRITES")
        }
        type Subscription { tick: Int @mcp(scope: "x") }
    "#
    .replace("WRITES", &"w".repeat(201));
    let Err(SurfaceError::Invalid(problems)) = McpSurface::from_sdl(&sdl) else {
        panic!("expected problems");
    };
    let expected = [
        Problem::MissingScope {
            field: "Query.a".into(),
        },
        Problem::Subscription {
            field: "Subscription.tick".into(),
        },
        Problem::NotRoot {
            field: "Thing.name".into(),
        },
        Problem::Upload {
            field: "Mutation.upload".into(),
            argument: "avatar.file".into(),
        },
        Problem::DuplicateName {
            name: "foo_bar".into(),
            first: "Query.fooBar".into(),
            second: "Query.foo_bar".into(),
        },
        Problem::WritesOnQuery {
            field: "Query.b".into(),
        },
        Problem::WritesTooLong {
            field: "Mutation.long".into(),
        },
        Problem::UnknownType {
            field: "Query.lost".into(),
            type_name: "Missing".into(),
        },
    ];
    for p in &expected {
        assert!(problems.contains(p), "missing {p:?} in {problems:#?}");
    }
    assert_eq!(problems.len(), expected.len(), "{problems:#?}");
    let mut sorted = problems.clone();
    sorted.sort();
    assert_eq!(problems, sorted);
}

#[test]
fn unparseable_sdl_is_an_error() {
    assert!(matches!(
        McpSurface::from_sdl("type {"),
        Err(SurfaceError::Parse(_))
    ));
}

#[test]
fn a_schema_without_marks_has_no_tools() {
    let s = McpSurface::from_sdl("type Query { a: Int }").unwrap();
    assert_eq!(s.tools().len(), 0);
}
