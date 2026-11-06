//! wasm-bindgen re-exports for schema crates that run in the browser.

pub use tsify::Tsify;
pub use wasm_bindgen;

/// A `serde-wasm-bindgen` serializer whose output matches `JSON.parse` of the serde JSON form:
/// maps become plain objects and 64-bit integers become `number`, never `BigInt`.
#[must_use]
pub const fn json_serializer() -> serde_wasm_bindgen::Serializer {
    serde_wasm_bindgen::Serializer::json_compatible()
}
