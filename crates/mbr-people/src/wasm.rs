//! wasm-bindgen exports (feature `wasm`): `createPerson` and `fillPerson`, bundled by
//! `mbr-capture-wasm`. Ids and times come from the caller so the core stays RNG- and clock-free.
#![allow(clippy::needless_pass_by_value)]

use chrono::{DateTime, Utc};
use mbr_codes::Reading;
use mbr_contract_kit::json_serializer;
use mbr_tenancy::{PersonId, TenantId};
use serde::Serialize;
use serde::de::DeserializeOwned;
use wasm_bindgen::prelude::*;

use crate::{Person, PersonInput, Source};

fn to_js<T: Serialize>(value: &T) -> Result<JsValue, JsError> {
    value
        .serialize(&json_serializer())
        .map_err(|e| JsError::new(&e.to_string()))
}

fn from_js<T: DeserializeOwned>(what: &str, v: JsValue) -> Result<T, JsError> {
    serde_wasm_bindgen::from_value(v).map_err(|e| JsError::new(&format!("{what}: {e}")))
}

fn time(what: &str, s: &str) -> Result<DateTime<Utc>, JsError> {
    DateTime::parse_from_rfc3339(s)
        .map(|t| t.with_timezone(&Utc))
        .map_err(|e| JsError::new(&format!("{what}: {e}")))
}

/// `Person::create`. `reading` may be `undefined`; `issuer` makes its id a strong key.
///
/// # Errors
/// Bad shapes, a bad time, or a typed value over its cap.
#[wasm_bindgen(js_name = createPerson)]
pub fn create_person(
    id: String,
    tenant: String,
    typed: JsValue,
    reading: JsValue,
    issuer: Option<String>,
    now: String,
) -> Result<JsValue, JsError> {
    let id: PersonId = from_js("id", JsValue::from_str(&id))?;
    let tenant: TenantId = from_js("tenant", JsValue::from_str(&tenant))?;
    let typed: PersonInput = if typed.is_undefined() || typed.is_null() {
        PersonInput::default()
    } else {
        from_js("typed", typed)?
    };
    let reading: Option<Reading> = if reading.is_undefined() || reading.is_null() {
        None
    } else {
        Some(from_js("reading", reading)?)
    };
    let p = Person::create(
        id,
        tenant,
        typed,
        reading.as_ref().map(|r| (r, issuer.as_deref())),
        time("now", &now)?,
    )
    .map_err(|e| JsError::new(&e.to_string()))?;
    to_js(&p)
}

/// `Person::fill` with a reading's own format as the source; returns the person.
///
/// # Errors
/// Bad shapes or a bad time.
#[wasm_bindgen(js_name = fillPerson)]
pub fn fill_person(person: JsValue, reading: JsValue, now: String) -> Result<JsValue, JsError> {
    let mut p: Person = from_js("person", person)?;
    let r: Reading = from_js("reading", reading)?;
    p.fill(&r, &Source::Read(r.format), time("now", &now)?);
    to_js(&p)
}
