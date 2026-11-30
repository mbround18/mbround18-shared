//! wasm-bindgen exports (feature `wasm`): `onNow` and `formatLocal`, bundled by
//! `mbr-capture-wasm`.
#![allow(clippy::needless_pass_by_value)]

use chrono::{DateTime, Utc};
use mbr_contract_kit::json_serializer;
use serde::Serialize;
use wasm_bindgen::prelude::*;

use crate::{Gathering, parse_tz};

fn to_js<T: Serialize>(value: &T) -> Result<JsValue, JsError> {
    value
        .serialize(&json_serializer())
        .map_err(|e| JsError::new(&e.to_string()))
}

fn instant(now: &str) -> Result<DateTime<Utc>, JsError> {
    DateTime::parse_from_rfc3339(now)
        .map(|t| t.with_timezone(&Utc))
        .map_err(|e| JsError::new(&format!("now: {e}")))
}

/// The gatherings open at `now` (RFC 3339), from an array of `Gathering`.
///
/// # Errors
/// When `gatherings` does not have the `Gathering[]` shape or `now` is not RFC 3339.
#[wasm_bindgen(js_name = onNow)]
pub fn on_now(gatherings: JsValue, now: &str) -> Result<JsValue, JsError> {
    let gs: Vec<Gathering> = serde_wasm_bindgen::from_value(gatherings)
        .map_err(|e| JsError::new(&format!("gatherings: {e}")))?;
    to_js(&crate::on_now(&gs, instant(now)?))
}

/// `now` (RFC 3339) as `YYYY-MM-DD HH:MM:SS` in the IANA zone `tz`.
///
/// # Errors
/// When `now` is not RFC 3339 or `tz` is not an IANA name.
#[wasm_bindgen(js_name = formatLocal)]
pub fn format_local(now: &str, tz: &str) -> Result<String, JsError> {
    let tz = parse_tz(tz).map_err(|e| JsError::new(&e.to_string()))?;
    Ok(crate::format_local(instant(now)?, &tz))
}
