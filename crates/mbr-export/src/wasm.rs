//! wasm-bindgen exports (feature `wasm`): `csvCell`, bundled by `mbr-capture-wasm`.

use wasm_bindgen::prelude::*;

/// One CSV cell: defused, then quoted when needed.
#[must_use]
#[wasm_bindgen(js_name = csvCell)]
pub fn csv_cell(value: &str) -> String {
    crate::csv::cell(value).into_owned()
}
