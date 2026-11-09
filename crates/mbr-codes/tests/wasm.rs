//! `fixtures/read.json` through the wasm-bindgen exports (SC-001).
#![cfg(target_arch = "wasm32")]
#![allow(clippy::unwrap_used, missing_docs)]

use mbr_codes::{Reading, wasm};
use serde_json::Value;
use wasm_bindgen::JsValue;
use wasm_bindgen_test::wasm_bindgen_test;

#[wasm_bindgen_test]
fn fixture_table() {
    let table: Value = serde_json::from_str(include_str!("../fixtures/read.json")).unwrap();
    for case in table["cases"].as_array().unwrap() {
        let want: Reading = serde_json::from_value(case["expect"].clone()).unwrap();
        let got: Reading =
            serde_wasm_bindgen::from_value(wasm::read(case["raw"].as_str().unwrap()).unwrap())
                .unwrap();
        assert_eq!(got, want, "case: {}", case["name"]);
        let again: Reading = serde_wasm_bindgen::from_value(
            wasm::read_with(case["raw"].as_str().unwrap(), JsValue::UNDEFINED).unwrap(),
        )
        .unwrap();
        assert_eq!(again, want);
    }
}
