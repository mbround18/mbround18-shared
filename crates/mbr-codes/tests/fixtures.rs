//! T008: the spec's C1 test cases (`fixtures/read.json`, shared with `tests/wasm.rs`).
#![allow(clippy::unwrap_used, missing_docs)]

use mbr_codes::{Reading, read};
use serde_json::Value;

#[test]
fn fixture_table() {
    let table: Value = serde_json::from_str(include_str!("../fixtures/read.json")).unwrap();
    let cases = table["cases"].as_array().unwrap();
    assert!(cases.len() >= 10);
    for case in cases {
        let want: Reading = serde_json::from_value(case["expect"].clone()).unwrap();
        let got = read(case["raw"].as_str().unwrap());
        assert_eq!(got, want, "case: {}", case["name"]);
    }
}

#[test]
fn reading_never_panics_on_odd_input() {
    for raw in [
        "$",
        "$$$$",
        "0$$$$",
        "BEGIN:VCARD",
        "MECARD:",
        "MECARD:N:;;",
        "http://",
        "\u{0}\u{feff}",
        "BEGIN:VCARD\n:\n;:\nEND:VCARD",
    ] {
        let _ = read(raw);
    }
    assert_eq!(read("0$$$$").name, None);
}
