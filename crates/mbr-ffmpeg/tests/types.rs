//! The serde shape of the boundary types, and failure classification.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_ffmpeg::{Failure, FailureCode, Limits, Probe};

#[test]
fn limits_default_and_its_wire_shape() {
    let limits = Limits::default();
    assert_eq!(limits.allowed_duration_ms(), 90_250);
    let json = serde_json::to_string(&limits).unwrap();
    assert_eq!(
        json,
        r#"{"maxDurationMs":90000,"durationToleranceMs":250,"maxShortSide":1080,"ladder":[1080,720,480],"posterShortSide":720}"#
    );
    assert_eq!(serde_json::from_str::<Limits>(&json).unwrap(), limits);
}

#[test]
fn probe_reads_camel_case() {
    let p: Probe = serde_json::from_str(
        r#"{"durationMs":1,"width":2,"height":2,"hasAudio":false,"videoCodec":"h264","hdr":false,"rotation":0}"#,
    )
    .unwrap();
    assert_eq!(
        p,
        Probe {
            duration_ms: 1,
            width: 2,
            height: 2,
            has_audio: false,
            video_codec: "h264".into(),
            hdr: false,
            rotation: 0,
        }
    );
    assert_eq!(
        serde_json::to_value(&p).unwrap()["videoCodec"],
        serde_json::json!("h264")
    );
}

#[test]
fn failure_codes_are_snake_case_and_only_the_environment_retries() {
    let all = [
        (FailureCode::TooLong, "too_long", false),
        (FailureCode::Unreadable, "unreadable", false),
        (FailureCode::UnsupportedFormat, "unsupported_format", false),
        (FailureCode::ProcessingFailed, "processing_failed", true),
        (FailureCode::OriginalMissing, "original_missing", true),
        (FailureCode::Timeout, "timeout", true),
        (FailureCode::ToolUnavailable, "tool_unavailable", true),
    ];
    for (code, name, retry) in all {
        assert_eq!(serde_json::to_string(&code).unwrap(), format!("\"{name}\""));
        assert_eq!(
            serde_json::from_str::<FailureCode>(&format!("\"{name}\"")).unwrap(),
            code
        );
        assert_eq!(code.as_str(), name);
        assert_eq!(code.to_string(), name);
        assert_eq!(code.retryable(), retry, "{name}");
        assert_ne!(code.message(), "");
    }
}

#[test]
fn a_failure_displays_its_code_and_detail() {
    let f = Failure::unreadable("no video stream");
    assert_eq!(f.code, FailureCode::Unreadable);
    assert_eq!(f.to_string(), "unreadable: no video stream");
    let e: Box<dyn std::error::Error> = Box::new(Failure::processing("x"));
    assert_eq!(e.to_string(), "processing_failed: x");
}
