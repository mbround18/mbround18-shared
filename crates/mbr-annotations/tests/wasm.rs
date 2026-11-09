//! `fixtures/tags.json` through the wasm-bindgen export `normaliseTags` (SC-001).
#![cfg(target_arch = "wasm32")]
#![allow(clippy::unwrap_used, missing_docs)]

use mbr_annotations::wasm;
use serde_json::Value;
use wasm_bindgen_test::wasm_bindgen_test;

#[wasm_bindgen_test]
fn fixture_table() {
    let table: Value = serde_json::from_str(include_str!("../fixtures/tags.json")).unwrap();
    let set: Vec<String> = serde_json::from_value(table["set"].clone()).unwrap();
    for case in table["cases"].as_array().unwrap() {
        let input: Vec<String> = serde_json::from_value(case["input"].clone()).unwrap();
        let got = wasm::normalise_tags(set.clone(), input);
        if case["error"].is_string() {
            assert!(got.is_err(), "case: {}", case["name"]);
        } else {
            let want: Vec<String> = serde_json::from_value(case["expect"].clone()).unwrap();
            assert_eq!(got.ok().unwrap(), want, "case: {}", case["name"]);
        }
    }
}
