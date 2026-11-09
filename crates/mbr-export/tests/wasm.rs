//! `fixtures/csv.json` through the wasm-bindgen export `csvCell` (SC-001).
#![cfg(target_arch = "wasm32")]
#![allow(clippy::unwrap_used, missing_docs)]

use mbr_export::wasm;
use serde_json::Value;
use wasm_bindgen_test::wasm_bindgen_test;

#[wasm_bindgen_test]
fn fixture_table() {
    let table: Value = serde_json::from_str(include_str!("../fixtures/csv.json")).unwrap();
    for case in table["cases"].as_array().unwrap() {
        let got = wasm::csv_cell(case["input"].as_str().unwrap());
        assert_eq!(
            got,
            case["cell"].as_str().unwrap(),
            "case: {}",
            case["name"]
        );
    }
}
