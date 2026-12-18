//! The port's types: codes, validation, redaction and fingerprints.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_imagegen::{GenerateError, GenerateRequest, GeneratedImage, sha256_fingerprint};

const CODES: [&str; 7] = [
    "generator_unreachable",
    "workflow_refused",
    "out_of_memory",
    "bad_output",
    "cancelled",
    "timeout",
    "other",
];

fn req() -> GenerateRequest {
    GenerateRequest::new("a crowned stag", 1024, 768, 1 << 20).with_run_label("job-1")
}

#[test]
fn every_error_has_a_stable_code() {
    let cases = [
        (GenerateError::Unreachable, "generator_unreachable"),
        (GenerateError::Refused("x".into()), "workflow_refused"),
        (GenerateError::OutOfMemory, "out_of_memory"),
        (GenerateError::BadOutput("x".into()), "bad_output"),
        (GenerateError::Cancelled, "cancelled"),
        (GenerateError::Timeout, "timeout"),
        (GenerateError::Busy, "other"),
        (GenerateError::Protocol("x".into()), "other"),
        (GenerateError::Invalid("width"), "other"),
    ];
    for (error, code) in cases {
        assert_eq!(error.code(), code, "{error:?}");
        assert!(CODES.contains(&error.code()));
    }
}

#[test]
fn fingerprint_is_prefixed_hex() {
    assert_eq!(
        sha256_fingerprint(b"abc"),
        "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn zero_sizes_are_invalid_and_named() {
    assert_eq!(req().validate(), Ok(()));
    for (field, mut bad) in [("width", req()), ("height", req()), ("max_bytes", req())] {
        match field {
            "width" => bad.width = 0,
            "height" => bad.height = 0,
            _ => bad.max_bytes = 0,
        }
        let err = bad.validate().unwrap_err();
        assert_eq!(err, GenerateError::Invalid(field));
        assert!(err.to_string().contains(field), "{err}");
    }
}

#[test]
fn debug_hides_the_prompt_and_the_bytes() {
    let request = req().with_negative_prompt("blurry hands");
    let debug = format!("{request:?}");
    assert!(!debug.contains("crowned"), "{debug}");
    assert!(!debug.contains("blurry"), "{debug}");
    let image = GeneratedImage {
        bytes: bytes::Bytes::from_static(b"\x89PNGsecret-pixels"),
        content_type: "image/png".into(),
        seed_used: Some(1),
    };
    assert!(!format!("{image:?}").contains("secret-pixels"));
}

#[test]
fn redaction_removes_secrets_and_bounds_length() {
    let reason = format!(
        "bad input 'a crowned stag' at http://10.0.0.5:8188/prompt {}",
        "x".repeat(500)
    );
    let clean = mbr_imagegen::redact(&reason, &["a crowned stag", "", "10.0.0.5:8188"]);
    assert!(!clean.contains("crowned"), "{clean}");
    assert!(!clean.contains("10.0.0.5"), "{clean}");
    assert!(clean.contains("[redacted]"));
    assert!(clean.chars().count() <= 200);
}
