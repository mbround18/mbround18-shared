//! Canonical SDL, drift assertion and bless-or-assert (US3).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;

use mbr_graphql_axum::contract::{
    CanonicalSdl, ContractError, Side, assert_sdl_matches, bless_or_assert_with,
};

const BASE: &str = include_str!("fixtures/base.graphql");
const REORDERED: &str = include_str!("fixtures/reordered.graphql");
const RENAMED: &str = include_str!("fixtures/renamed.graphql");
const CANONICAL: &str = include_str!("fixtures/base.canonical.txt");
const VAR: &str = "TEST_SCHEMA_BLESS";

fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

#[test]
fn base_canonicalises_to_the_hand_written_text() {
    assert_eq!(CanonicalSdl::parse(BASE).unwrap().text(), CANONICAL);
}

#[test]
fn order_descriptions_directives_and_extends_do_not_matter() {
    assert_sdl_matches(BASE, REORDERED).unwrap();
    assert_eq!(
        CanonicalSdl::parse(BASE).unwrap().hash_hex(),
        CanonicalSdl::parse(REORDERED).unwrap().hash_hex()
    );
}

#[test]
fn a_renamed_field_is_a_mismatch_naming_both_lines() {
    let Err(ContractError::Mismatch { diff }) = assert_sdl_matches(BASE, RENAMED) else {
        panic!("expected a mismatch");
    };
    assert!(diff.contains("-Query.ping: String!"), "{diff}");
    assert!(diff.contains("+Query.pong: String!"), "{diff}");
    assert_eq!(diff.lines().count(), 2, "{diff}");
}

#[test]
fn defaults_and_nullability_are_significant() {
    let a = "type Query { f(n: Int = 1): Int }";
    assert!(assert_sdl_matches(a, "type Query { f(n: Int = 2): Int }").is_err());
    assert!(assert_sdl_matches(a, "type Query { f(n: Int = 1): Int! }").is_err());
    assert!(assert_sdl_matches(a, "type Query { f(n: Int! = 1): Int }").is_err());
}

#[test]
fn implicit_roots_without_a_schema_block() {
    let c = CanonicalSdl::parse("type Query { a: Int } type Mutation { b: Int }").unwrap();
    assert!(c.lines().contains(&"schema.query = Query".to_owned()));
    assert!(c.lines().contains(&"schema.mutation = Mutation".to_owned()));
    assert!(!c.text().contains("schema.subscription"));
}

#[test]
fn string_defaults_use_graphql_escaping() {
    let c = CanonicalSdl::parse(r#"input I { s: String = "a\tb\u0001\\" }"#).unwrap();
    assert_eq!(c.text(), "I.s: String = \"a\\tb\\u0001\\\\\"\ninput I\n");
}

#[test]
fn malformed_sdl_is_a_parse_error_on_the_right_side() {
    let err = assert_sdl_matches(BASE, "type Query {").unwrap_err();
    assert!(
        matches!(
            err,
            ContractError::Parse {
                which: Side::Actual,
                ..
            }
        ),
        "{err:?}"
    );
    let err = assert_sdl_matches("type {", BASE).unwrap_err();
    assert!(
        matches!(
            err,
            ContractError::Parse {
                which: Side::Expected,
                ..
            }
        ),
        "{err:?}"
    );
}

#[test]
fn missing_file_without_bless_is_read_with_a_hint() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("schema.graphql");
    let err = bless_or_assert_with(&path, BASE, VAR, &env(&[])).unwrap_err();
    let ContractError::Read { hint, .. } = &err else {
        panic!("expected Read, got {err:?}");
    };
    assert!(hint.contains("TEST_SCHEMA_BLESS=1"), "{hint}");
    assert!(!path.exists());
}

#[test]
fn bless_writes_then_asserts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested/schema.graphql");
    let sdl = "type Query {\r\n  ping: String!\r\n}\n\n\n";
    for on in ["1", "true", "TRUE"] {
        bless_or_assert_with(&path, sdl, VAR, &env(&[(VAR, on)])).unwrap();
    }
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "type Query {\n  ping: String!\n}\n"
    );
    bless_or_assert_with(&path, sdl, VAR, &env(&[])).unwrap();
    let drift = bless_or_assert_with(&path, "type Query { pong: String! }", VAR, &env(&[]));
    assert!(matches!(drift, Err(ContractError::Mismatch { .. })));
}

#[test]
fn bless_is_refused_in_ci_and_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("schema.graphql");
    std::fs::write(&path, "type Query { old: Int }\n").unwrap();
    let err =
        bless_or_assert_with(&path, BASE, VAR, &env(&[(VAR, "1"), ("CI", "true")])).unwrap_err();
    assert!(
        matches!(&err, ContractError::BlessInCi { var } if var == VAR),
        "{err:?}"
    );
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "type Query { old: Int }\n"
    );
    // An empty CI does not count, and other values of the variable do not bless.
    bless_or_assert_with(&path, BASE, VAR, &env(&[(VAR, "1"), ("CI", "")])).unwrap();
    let not_bless = bless_or_assert_with(&path, RENAMED, VAR, &env(&[(VAR, "yes")]));
    assert!(matches!(not_bless, Err(ContractError::Mismatch { .. })));
}
