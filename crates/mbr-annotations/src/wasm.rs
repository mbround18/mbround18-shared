//! wasm-bindgen exports (feature `wasm`): `normaliseTags`, bundled by `mbr-capture-wasm`.
#![allow(clippy::needless_pass_by_value)]

use wasm_bindgen::prelude::*;

/// `input` in the order of the tag list `set`, without duplicates.
///
/// # Errors
/// `unknown tag "<tag>"` for a tag not in `set`.
#[wasm_bindgen(js_name = normaliseTags)]
pub fn normalise_tags(set: Vec<String>, input: Vec<String>) -> Result<Vec<String>, JsError> {
    crate::normalise_tags(&set, &input).map_err(|e| JsError::new(&e.to_string()))
}
