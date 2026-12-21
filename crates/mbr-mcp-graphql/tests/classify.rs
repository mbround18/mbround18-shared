//! US4: a service test keeps every root field classified.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "fixtures/lore.rs"]
mod lore;

use mbr_mcp_graphql::{Classification, Finding};

#[test]
fn the_fixture_is_classified() {
    Classification::from_schema(&lore::schema().0).assert_classified(&["Query.health"]);
}

#[test]
fn every_kind_of_finding() {
    let sdl = r#"
        scalar Upload
        type Query { a: Int b: Int @mcp(scope: "x") c: Int }
        type Mutation { up(file: Upload!): Int @mcp(scope: "x") }
        type Subscription { tick: Int @mcp(scope: "x") }
    "#;
    let found = Classification::from_sdl(sdl)
        .unwrap()
        .check(&["Query.b", "Query.c", "Query.gone"]);
    assert_eq!(
        found,
        [
            Finding::Unclassified {
                type_name: "Query".into(),
                field: "a".into()
            },
            Finding::MarkedSubscription {
                field: "Subscription.tick".into()
            },
            Finding::UploadArgument {
                type_name: "Mutation".into(),
                field: "up".into(),
                argument: "file".into()
            },
            Finding::NotExposedButMarked {
                type_name: "Query".into(),
                field: "b".into()
            },
            Finding::UnknownNotExposed {
                name: "Query.gone".into()
            },
        ]
    );
}

#[test]
#[should_panic(expected = "Query.health is neither marked @mcp nor listed as not exposed")]
fn assert_names_the_field() {
    Classification::from_schema(&lore::schema().0).assert_classified(&[]);
}
