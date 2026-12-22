//! `fixtures/rolls.json` in WebAssembly. See `tests/fixtures.rs`.

#![cfg(target_arch = "wasm32")]
#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

use mbr_dice::wasm::{roll, validate_formula};
use serde_json::Value;
use wasm_bindgen::JsValue;
use wasm_bindgen_test::wasm_bindgen_test;

#[wasm_bindgen_test]
fn every_case_gives_the_recorded_roll() {
    let table: Value = serde_json::from_str(include_str!("../fixtures/rolls.json")).unwrap();
    for case in table["cases"].as_array().unwrap() {
        let formula = case["formula"].as_str().unwrap();
        let seed: Vec<u32> = serde_json::from_value(case["seed"].clone()).unwrap();
        let dialect = case["dialect"].as_str().map(str::to_string);
        let out = roll(formula, &case["bindings"].to_string(), &seed, dialect)
            .map_err(JsValue::from)
            .unwrap();
        let out: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(out, case["roll"], "{formula}");
    }
    for formula in table["invalid"].as_array().unwrap() {
        assert!(
            !validate_formula(formula.as_str().unwrap(), None),
            "{formula}"
        );
    }
}

#[wasm_bindgen_test]
fn a_refused_formula_throws() {
    assert!(roll("1d20 +", "", &[1], None).is_err());
}
