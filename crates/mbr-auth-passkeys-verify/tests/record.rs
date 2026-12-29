//! The record has exactly one byte form.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::{Duration, SystemTime};

use mbr_auth_passkeys_verify::{ApprovalRecord, MAX_RECORD_BYTES, VerifyError};
use serde_json::{Map, Value, json};

fn body(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        other => panic!("not an object: {other}"),
    }
}

fn record(value: Value) -> Result<ApprovalRecord, VerifyError> {
    ApprovalRecord::new("test.approval", "r1", 1_700_000_060, body(value))
}

#[test]
fn canonical_bytes_are_fixed() {
    let made = record(json!({
        "z": [1, -2, true, null],
        "a": {"y": "é\u{1}\n\"\\/\u{7f}", "B": 9_007_199_254_740_991_i64},
    }))
    .unwrap();
    let expected = concat!(
        r#"{"body":{"a":{"B":9007199254740991,"y":"é\u0001\n\"\\/"#,
        "\u{7f}",
        r#""},"z":[1,-2,true,null]},"context":"test.approval","expires_at":1700000060,"id":"r1","v":1}"#
    );
    assert_eq!(String::from_utf8(made.to_bytes()).unwrap(), expected);
    assert_eq!(ApprovalRecord::parse(expected.as_bytes()).unwrap(), made);
}

#[test]
fn the_challenge_is_the_sha256_of_the_bytes() {
    // printf '%s' '{"body":{},"context":"c","expires_at":1,"id":"i","v":1}' | sha256sum
    let made = ApprovalRecord::new("c", "i", 1, Map::new()).unwrap();
    assert_eq!(
        made.to_bytes(),
        br#"{"body":{},"context":"c","expires_at":1,"id":"i","v":1}"#
    );
    assert_eq!(
        made.challenge(),
        [
            0x32, 0xfb, 0x3f, 0x75, 0x0d, 0x9d, 0x55, 0xaa, 0x45, 0xda, 0x36, 0x34, 0x8a, 0x25,
            0xcc, 0x1e, 0xdd, 0x36, 0x70, 0x84, 0x07, 0x80, 0xdb, 0xce, 0x3b, 0x1d, 0x6f, 0xdf,
            0x6b, 0xa3, 0x87, 0x50
        ]
    );
}

#[test]
fn other_forms_are_refused() {
    let cases = [
        (
            "whitespace",
            r#"{"body":{}, "context":"c","expires_at":1,"id":"i","v":1}"#,
        ),
        (
            "key order",
            r#"{"context":"c","body":{},"expires_at":1,"id":"i","v":1}"#,
        ),
        (
            "body key order",
            r#"{"body":{"b":1,"a":1},"context":"c","expires_at":1,"id":"i","v":1}"#,
        ),
        (
            "duplicate key",
            r#"{"body":{},"context":"c","expires_at":1,"id":"i","id":"j","v":1}"#,
        ),
        (
            "duplicate body key",
            r#"{"body":{"a":1,"a":2},"context":"c","expires_at":1,"id":"i","v":1}"#,
        ),
        (
            "unknown field",
            r#"{"body":{},"context":"c","expires_at":1,"extra":1,"id":"i","v":1}"#,
        ),
        (
            "missing field",
            r#"{"body":{},"context":"c","expires_at":1,"v":1}"#,
        ),
        (
            "other version",
            r#"{"body":{},"context":"c","expires_at":1,"id":"i","v":2}"#,
        ),
        (
            "fraction",
            r#"{"body":{"a":1.0},"context":"c","expires_at":1,"id":"i","v":1}"#,
        ),
        (
            "negative zero",
            r#"{"body":{"a":-0},"context":"c","expires_at":1,"id":"i","v":1}"#,
        ),
        (
            "large integer",
            r#"{"body":{"a":9007199254740992},"context":"c","expires_at":1,"id":"i","v":1}"#,
        ),
        (
            "large expiry",
            r#"{"body":{},"context":"c","expires_at":9007199254740992,"id":"i","v":1}"#,
        ),
        (
            "needless escape",
            r#"{"body":{},"context":"\u0063","expires_at":1,"id":"i","v":1}"#,
        ),
        (
            "non-ASCII key",
            r#"{"body":{"é":1},"context":"c","expires_at":1,"id":"i","v":1}"#,
        ),
        (
            "empty id",
            r#"{"body":{},"context":"c","expires_at":1,"id":"","v":1}"#,
        ),
        (
            "body not an object",
            r#"{"body":[],"context":"c","expires_at":1,"id":"i","v":1}"#,
        ),
        (
            "trailing bytes",
            "{\"body\":{},\"context\":\"c\",\"expires_at\":1,\"id\":\"i\",\"v\":1}\n",
        ),
    ];
    for (name, text) in cases {
        let err = ApprovalRecord::parse(text.as_bytes()).expect_err(name);
        assert_eq!(err.code(), "invalid_record", "{name}");
    }
}

#[test]
fn a_record_that_could_not_be_read_back_cannot_be_made() {
    for bad in [
        json!({"a": 1.5}),
        json!({"a": u64::MAX}),
        json!({"a": -9_007_199_254_740_992_i64}),
        json!({"é": 1}),
    ] {
        assert_eq!(record(bad).unwrap_err().code(), "invalid_record");
    }
    let nested = (0..200).fold(json!(1), |inner, _| json!([inner]));
    assert_eq!(
        record(json!({"a": nested})).unwrap_err().code(),
        "invalid_record"
    );
    assert_eq!(
        record(json!({"a": "x".repeat(MAX_RECORD_BYTES)})).unwrap_err(),
        VerifyError::RecordTooLarge
    );
}

#[test]
fn expiry_is_exclusive() {
    let made = record(json!({})).unwrap();
    let at = |secs| SystemTime::UNIX_EPOCH + Duration::from_secs(secs);
    assert!(!made.is_expired(at(1_700_000_059)));
    assert!(made.is_expired(at(1_700_000_060)));
    assert_eq!(made.remaining(at(1_700_000_000)), Duration::from_mins(1));
    assert_eq!(made.remaining(at(1_800_000_000)), Duration::ZERO);
}
