//! Runs `fixtures/policy.json` against the native API. The same file runs through WASM
//! (`tests/wasm.rs`) and through `@mbround18/offline` (`policy.fixtures.test.ts`).
#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

use mbr_offline::{
    Attempt, Backoff, Crc32, Limiter, LimiterConfig, Override, Policy, SendOutcome, TimeoutRule,
    crc32_hex, upload_id,
};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Table {
    classify: Vec<ClassifyCase>,
    backoff: Vec<BackoffCase>,
    limiter: Vec<LimiterCase>,
    timeout: Vec<TimeoutCase>,
    crc: Vec<CrcCase>,
    upload_id: Vec<IdCase>,
}

#[derive(Deserialize)]
struct ClassifyCase {
    name: String,
    attempt: Attempt,
    overrides: Vec<Override>,
    expect: SendOutcome,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BackoffCase {
    failures: u32,
    jitter: f64,
    delay_ms: u64,
}

#[derive(Deserialize)]
struct LimiterCase {
    name: String,
    config: LimiterConfig,
    events: String,
    limits: Vec<u32>,
}

#[derive(Deserialize)]
struct TimeoutCase {
    bytes: u64,
    rate: Option<f64>,
    ms: u64,
    starved: bool,
}

#[derive(Deserialize)]
struct CrcCase {
    text: String,
    hex: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IdCase {
    key: String,
    size: u64,
    modified_ms: i64,
    chunk_size: u32,
    id: String,
}

fn table() -> Table {
    serde_json::from_str(include_str!("../fixtures/policy.json")).unwrap()
}

#[test]
fn classify_table() {
    let t = table();
    assert!(t.classify.len() >= 14);
    for case in t.classify {
        let policy = Policy::new(case.overrides);
        assert_eq!(
            policy.classify(&case.attempt),
            case.expect,
            "case: {}",
            case.name
        );
    }
}

#[test]
fn backoff_table() {
    let b = Backoff::default();
    for case in table().backoff {
        assert_eq!(
            b.delay_ms(case.failures, case.jitter),
            case.delay_ms,
            "failures {} jitter {}",
            case.failures,
            case.jitter
        );
    }
}

#[test]
fn limiter_table() {
    for case in table().limiter {
        let mut l = Limiter::new(case.config).unwrap();
        let got: Vec<u32> = case
            .events
            .chars()
            .map(|e| {
                if e == 's' {
                    l.success();
                } else {
                    l.failure();
                }
                l.limit()
            })
            .collect();
        assert_eq!(got, case.limits, "case: {}", case.name);
    }
}

#[test]
fn timeout_table() {
    let rule = TimeoutRule::default();
    for case in table().timeout {
        assert_eq!(
            rule.timeout_ms(case.bytes, case.rate),
            case.ms,
            "{} B at {:?}",
            case.bytes,
            case.rate
        );
        assert_eq!(
            rule.starved(case.rate),
            case.starved,
            "starved at {:?}",
            case.rate
        );
    }
}

#[test]
fn crc_table() {
    for case in table().crc {
        let mut c = Crc32::new();
        c.update(case.text.as_bytes());
        assert_eq!(crc32_hex(c.finish()), case.hex, "text {:?}", case.text);
    }
}

#[test]
fn upload_id_table() {
    for case in table().upload_id {
        assert_eq!(
            upload_id(&case.key, case.size, case.modified_ms, case.chunk_size),
            case.id,
            "{}",
            case.key
        );
    }
}
