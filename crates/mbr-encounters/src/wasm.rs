//! wasm-bindgen exports (feature `wasm`): `encounterKey` and `validateEncounter`, bundled by
//! `mbr-capture-wasm`.
#![allow(clippy::needless_pass_by_value)]

use chrono::{DateTime, Utc};
use mbr_tenancy::{ContextRef, TenantId};
use serde::de::DeserializeOwned;
use uuid::Uuid;
use wasm_bindgen::prelude::*;

use crate::NewEncounter;

fn from_js<T: DeserializeOwned>(what: &str, v: JsValue) -> Result<T, JsError> {
    serde_wasm_bindgen::from_value(v).map_err(|e| JsError::new(&format!("{what}: {e}")))
}

/// The FR-305 idempotency key: `enc:<tenant>:<kind>:<id>:<sha256(raw)>` for a scanned code,
/// `enc:client:<clientId>` when `raw` is missing or blank.
///
/// # Errors
/// A bad tenant, context or client id.
#[wasm_bindgen(js_name = encounterKey)]
pub fn encounter_key(
    tenant: String,
    kind: String,
    id: String,
    raw: Option<String>,
    client_id: String,
) -> Result<String, JsError> {
    let tenant: TenantId = from_js("tenant", JsValue::from_str(&tenant))?;
    let context = ContextRef::new(kind, id).map_err(|e| JsError::new(&e.to_string()))?;
    let client =
        Uuid::parse_str(&client_id).map_err(|e| JsError::new(&format!("clientId: {e}")))?;
    let mut new = NewEncounter::new(context, DateTime::<Utc>::UNIX_EPOCH);
    new.raw = raw;
    Ok(crate::key(tenant, &new, client).to_string())
}

/// `NewEncounter::validate` on a JSON value, so the form shows the server's own errors.
///
/// # Errors
/// A bad shape, or the rule it breaks.
#[wasm_bindgen(js_name = validateEncounter)]
pub fn validate_encounter(value: JsValue) -> Result<(), JsError> {
    let new: NewEncounter = from_js("encounter", value)?;
    new.validate().map_err(|e| JsError::new(&e.to_string()))
}
