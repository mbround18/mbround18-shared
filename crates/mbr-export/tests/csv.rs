//! T039: the contracts/csv.md table (`fixtures/csv.json`, shared with `tests/wasm.rs`) and
//! whole documents.
#![allow(clippy::unwrap_used, missing_docs)]

use std::borrow::Cow;

use mbr_export::Column;
use mbr_export::csv::{cell, defuse, write};
use serde_json::Value;

#[test]
fn fixture_table() {
    let table: Value = serde_json::from_str(include_str!("../fixtures/csv.json")).unwrap();
    let cases = table["cases"].as_array().unwrap();
    assert!(cases.len() >= 10);
    for case in cases {
        let input = case["input"].as_str().unwrap();
        assert_eq!(
            cell(input),
            case["cell"].as_str().unwrap(),
            "case: {}",
            case["name"]
        );
    }
}

#[test]
fn the_spec_cases() {
    assert_eq!(cell("Acme, Inc."), r#""Acme, Inc.""#);
    assert_eq!(cell(r#"say "hi""#), r#""say ""hi""""#);
    assert_eq!(cell("=HYPERLINK(1)"), "'=HYPERLINK(1)");
    assert_eq!(cell("+1 555"), "'+1 555");
}

#[test]
fn defuse_covers_the_owasp_list_and_borrows_otherwise() {
    for lead in ['=', '+', '-', '@', '\t', '\r'] {
        let v = format!("{lead}x");
        assert_eq!(defuse(&v), format!("'{v}"), "{lead:?}");
    }
    for safe in ["x=", "", " -1", "'=already", "1+1"] {
        assert!(matches!(defuse(safe), Cow::Borrowed(_)), "{safe:?}");
        assert!(matches!(cell(safe), Cow::Borrowed(_)), "{safe:?}");
    }
}

struct Lead {
    name: &'static str,
    company: &'static str,
    note: &'static str,
}

fn columns() -> Vec<Column<Lead>> {
    vec![
        Column::new("name", |l: &Lead| l.name.to_owned()),
        Column::new("company", |l: &Lead| l.company.to_owned()),
        Column::new("note", |l: &Lead| l.note.to_owned()),
    ]
}

#[test]
fn write_emits_header_and_rows_with_crlf_including_the_last() {
    let rows = [
        Lead {
            name: "Michael Bruno",
            company: "Acme, Inc.",
            note: "=cmd|' /C calc'!A0",
        },
        Lead {
            name: "@ann",
            company: "",
            note: "two\nlines",
        },
    ];
    assert_eq!(
        write(&columns(), &rows),
        "name,company,note\r\n\
         Michael Bruno,\"Acme, Inc.\",'=cmd|' /C calc'!A0\r\n\
         '@ann,,\"two\nlines\"\r\n"
    );
}

#[test]
fn write_with_no_rows_is_the_header_line() {
    assert_eq!(write::<Lead>(&columns(), &[]), "name,company,note\r\n");
    assert_eq!(write::<Lead>(&[], &[]), "\r\n");
}

#[test]
fn headers_are_cells_too() {
    let cols = [Column::new("=a, b", |&(): &()| String::new())];
    assert_eq!(write(&cols, &[()]), "\"'=a, b\"\r\n\r\n");
}
