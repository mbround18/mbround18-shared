//! `fixtures/policy.json` through the wasm-bindgen exports (`make offline-wasm-test`).
#![cfg(target_arch = "wasm32")]
#![allow(clippy::unwrap_used, missing_docs)]

use mbr_offline::{SendOutcome, wasm};
use serde::Serialize;
use serde_json::Value;
use wasm_bindgen::JsValue;
use wasm_bindgen_test::wasm_bindgen_test;

fn table() -> Value {
    serde_json::from_str(include_str!("../fixtures/policy.json")).unwrap()
}

fn js(v: &Value) -> JsValue {
    v.serialize(&serde_wasm_bindgen::Serializer::json_compatible())
        .unwrap()
}

#[wasm_bindgen_test]
fn classify_table() {
    for case in table()["classify"].as_array().unwrap() {
        let got = wasm::classify(js(&case["attempt"]), js(&case["overrides"])).unwrap();
        let got: SendOutcome = serde_wasm_bindgen::from_value(got).unwrap();
        let want: SendOutcome = serde_json::from_value(case["expect"].clone()).unwrap();
        assert_eq!(got, want, "case: {}", case["name"]);
    }
}

#[wasm_bindgen_test]
fn numeric_tables() {
    let t = table();
    for c in t["backoff"].as_array().unwrap() {
        let got = wasm::backoff_ms(
            c["failures"].as_u64().unwrap() as u32,
            c["jitter"].as_f64().unwrap(),
        );
        assert_eq!(got, c["delayMs"].as_f64().unwrap(), "{c}");
    }
    for c in t["timeout"].as_array().unwrap() {
        let rate = c["rate"].as_f64();
        assert_eq!(
            wasm::chunk_timeout_ms(c["bytes"].as_f64().unwrap(), rate),
            c["ms"].as_f64().unwrap(),
            "{c}"
        );
        assert_eq!(wasm::starved(rate), c["starved"].as_bool().unwrap(), "{c}");
    }
    for c in t["crc"].as_array().unwrap() {
        assert_eq!(
            wasm::crc32(c["text"].as_str().unwrap().as_bytes()),
            c["hex"].as_str().unwrap()
        );
    }
    for c in t["uploadId"].as_array().unwrap() {
        let id = wasm::upload_id(
            c["key"].as_str().unwrap(),
            c["size"].as_f64().unwrap(),
            c["modifiedMs"].as_f64().unwrap(),
            c["chunkSize"].as_u64().unwrap() as u32,
        );
        assert_eq!(id, c["id"].as_str().unwrap());
    }
}

#[wasm_bindgen_test]
fn limiter_table() {
    for c in table()["limiter"].as_array().unwrap() {
        let mut l = wasm::JsLimiter::new(js(&c["config"])).unwrap();
        let got: Vec<u64> = c["events"]
            .as_str()
            .unwrap()
            .chars()
            .map(|e| {
                if e == 's' {
                    l.success()
                } else {
                    l.failure()
                }
                u64::from(l.limit())
            })
            .collect();
        let want: Vec<u64> = c["limits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_u64().unwrap())
            .collect();
        assert_eq!(got, want, "{}", c["name"]);
    }
}
