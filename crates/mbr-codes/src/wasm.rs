//! wasm-bindgen exports (feature `wasm`): `read` and `readWith`, bundled by `mbr-capture-wasm`.
#![allow(clippy::needless_pass_by_value)]

use mbr_contract_kit::json_serializer;
use serde::Serialize;
use wasm_bindgen::prelude::*;

use crate::ReadPolicy;

fn to_js<T: Serialize>(value: &T) -> Result<JsValue, JsError> {
    value
        .serialize(&json_serializer())
        .map_err(|e| JsError::new(&e.to_string()))
}

/// Read a raw code with the default policy.
///
/// # Errors
/// Only if serialising the reading fails, which it does not.
#[wasm_bindgen(js_name = read)]
pub fn read(raw: &str) -> Result<JsValue, JsError> {
    to_js(&crate::read(raw))
}

/// Read with a `ReadPolicy`; `undefined` or `null` means the default.
///
/// # Errors
/// When `policy` does not have the `ReadPolicy` shape.
#[wasm_bindgen(js_name = readWith)]
pub fn read_with(raw: &str, policy: JsValue) -> Result<JsValue, JsError> {
    let policy: ReadPolicy = if policy.is_undefined() || policy.is_null() {
        ReadPolicy::default()
    } else {
        serde_wasm_bindgen::from_value(policy).map_err(|e| JsError::new(&format!("policy: {e}")))?
    };
    to_js(&crate::read_with(raw, &policy))
}
