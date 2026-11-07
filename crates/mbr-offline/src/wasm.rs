//! wasm-bindgen exports for `@mbround18/offline` (feature `wasm`, contracts/policy.md).
//!
//! Numbers cross as `f64` (JS `number`): wasm-bindgen would turn `u64`/`i64` into `BigInt`.
//! Structured values go through `serde-wasm-bindgen` with `json_serializer()`, so they match
//! `JSON.parse` of the serde JSON form.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::needless_pass_by_value
)]

use mbr_contract_kit::json_serializer;
use serde::Serialize;
use wasm_bindgen::prelude::*;

use crate::{
    Attempt, Backoff, ChunkPlan, LimiterConfig, Override, Policy, SendOutcome, TimeoutRule,
};

fn to_js<T: Serialize>(value: &T) -> Result<JsValue, JsError> {
    value
        .serialize(&json_serializer())
        .map_err(|e| JsError::new(&e.to_string()))
}

fn from_js<T: serde::de::DeserializeOwned>(value: JsValue, what: &str) -> Result<T, JsError> {
    serde_wasm_bindgen::from_value(value).map_err(|e| JsError::new(&format!("{what}: {e}")))
}

/// `f64` → `u64`: NaN and negatives are 0, fractions truncate. Safe for every size we handle
/// (JS numbers are exact up to 2^53).
fn u64_of(n: f64) -> u64 {
    if n.is_nan() || n <= 0.0 { 0 } else { n as u64 }
}

/// Classify one attempt; `overrides` may be `undefined`.
///
/// # Errors
/// When `attempt` or `overrides` does not have the documented shape.
#[wasm_bindgen]
pub fn classify(attempt: JsValue, overrides: JsValue) -> Result<JsValue, JsError> {
    let attempt: Attempt = from_js(attempt, "attempt")?;
    let overrides: Vec<Override> = if overrides.is_undefined() || overrides.is_null() {
        Vec::new()
    } else {
        from_js(overrides, "overrides")?
    };
    to_js(&Policy::new(overrides).classify(&attempt))
}

/// The larger of `Retry-After` and the backoff, at most one hour; `0` unless `outcome` is a retry.
///
/// # Errors
/// When `outcome` is not a `SendOutcome`.
#[wasm_bindgen(js_name = retryDelayMs)]
pub fn retry_delay_ms(outcome: JsValue, failures: u32, jitter: f64) -> Result<f64, JsError> {
    let outcome: SendOutcome = from_js(outcome, "outcome")?;
    Ok(Policy::default().retry_delay_ms(&outcome, failures, jitter) as f64)
}

/// The default backoff after `failures` failures.
#[wasm_bindgen(js_name = backoffMs)]
#[must_use]
pub fn backoff_ms(failures: u32, jitter: f64) -> f64 {
    Backoff::default().delay_ms(failures, jitter) as f64
}

/// Timeout for a chunk of `bytes` at `rate` B/s (`undefined` = unknown).
#[wasm_bindgen(js_name = chunkTimeoutMs)]
#[must_use]
pub fn chunk_timeout_ms(bytes: f64, rate: Option<f64>) -> f64 {
    TimeoutRule::default().timeout_ms(u64_of(bytes), rate) as f64
}

/// The rate is below the throughput floor.
#[wasm_bindgen]
#[must_use]
pub fn starved(rate: Option<f64>) -> bool {
    TimeoutRule::default().starved(rate)
}

/// `{ size, chunkSize, chunks }`.
///
/// # Errors
/// Empty file or zero chunk size.
#[wasm_bindgen(js_name = chunkPlan)]
pub fn chunk_plan(size: f64, chunk_size: u32) -> Result<JsValue, JsError> {
    let plan =
        ChunkPlan::new(u64_of(size), chunk_size).map_err(|e| JsError::new(&e.to_string()))?;
    to_js(&plan)
}

/// CRC-32 as 8 lowercase hex characters.
#[wasm_bindgen]
#[must_use]
pub fn crc32(bytes: &[u8]) -> String {
    crate::crc32_hex(crate::crc32(bytes))
}

/// The resumable upload id for a file.
#[wasm_bindgen(js_name = uploadId)]
#[must_use]
pub fn upload_id(key: &str, size: f64, modified_ms: f64, chunk_size: u32) -> String {
    let modified = if modified_ms.is_nan() {
        0
    } else {
        modified_ms as i64
    };
    crate::upload_id(key, u64_of(size), modified, chunk_size)
}

/// Streaming CRC-32.
#[wasm_bindgen(js_name = Crc32)]
#[derive(Debug, Default)]
pub struct JsCrc32(crate::Crc32);

#[wasm_bindgen(js_class = Crc32)]
impl JsCrc32 {
    /// A fresh checksum.
    #[wasm_bindgen(constructor)]
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed bytes.
    pub fn update(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    /// Hex checksum so far.
    #[must_use]
    pub fn finish(&self) -> String {
        crate::crc32_hex(self.0.finish())
    }
}

/// AIMD parallelism limiter.
#[wasm_bindgen(js_name = Limiter)]
#[derive(Debug)]
pub struct JsLimiter(crate::Limiter);

#[wasm_bindgen(js_class = Limiter)]
impl JsLimiter {
    /// `cfg` is `{ start, min, max }` or `undefined` for the defaults.
    ///
    /// # Errors
    /// Bad shape or `!(1 ≤ min ≤ start ≤ max)`.
    #[wasm_bindgen(constructor)]
    pub fn new(cfg: JsValue) -> Result<Self, JsError> {
        let cfg: LimiterConfig = if cfg.is_undefined() || cfg.is_null() {
            LimiterConfig::default()
        } else {
            from_js(cfg, "limiter config")?
        };
        crate::Limiter::new(cfg)
            .map(Self)
            .map_err(|e| JsError::new(&e.to_string()))
    }

    /// Current parallelism.
    #[wasm_bindgen(getter)]
    #[allow(clippy::missing_const_for_fn)] // wasm-bindgen exports cannot be const
    #[must_use]
    pub fn limit(&self) -> u32 {
        self.0.limit()
    }

    /// One request succeeded.
    pub fn success(&mut self) {
        self.0.success();
    }

    /// One request failed.
    pub fn failure(&mut self) {
        self.0.failure();
    }
}

/// Sliding-window throughput meter.
#[wasm_bindgen(js_name = Meter)]
#[derive(Debug)]
pub struct JsMeter(crate::Meter);

#[wasm_bindgen(js_class = Meter)]
impl JsMeter {
    /// `windowMs` defaults to 10 000.
    #[wasm_bindgen(constructor)]
    #[must_use]
    pub fn new(window_ms: Option<f64>) -> Self {
        Self(window_ms.map_or_else(crate::Meter::default, |w| crate::Meter::new(u64_of(w))))
    }

    /// Record `bytes` finished at `atMs`.
    pub fn add(&mut self, at_ms: f64, bytes: f64) {
        self.0.add(at_ms as i64, u64_of(bytes));
    }

    /// Bytes per second, or `undefined` with fewer than two samples.
    pub fn rate(&mut self, now_ms: f64) -> Option<f64> {
        self.0.rate(now_ms as i64)
    }
}
