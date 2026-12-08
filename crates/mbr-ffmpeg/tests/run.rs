//! The runner's public surface that needs no real ffmpeg: missing binaries,
//! version banners and output completeness.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

use mbr_ffmpeg::{FailureCode, Ffmpeg, Measured, Timeouts, check_complete, run::parse_version};

fn missing() -> Ffmpeg {
    Ffmpeg::new(
        "/nonexistent/ffmpeg",
        "/nonexistent/ffprobe",
        Timeouts::default(),
    )
}

#[tokio::test]
async fn a_missing_program_is_tool_unavailable() {
    let ff = missing();
    let f = ff.version().await.unwrap_err();
    assert_eq!(f.code, FailureCode::ToolUnavailable);
    assert!(f.code.retryable());
    // Not the file's fault, so not `unreadable`.
    assert_eq!(
        ff.probe(Path::new("/x")).await.unwrap_err().code,
        FailureCode::ToolUnavailable
    );
    assert_eq!(
        ff.still_size(Path::new("/x")).await.unwrap_err().code,
        FailureCode::ToolUnavailable
    );
}

#[test]
fn versions_are_read_from_the_banner() {
    assert_eq!(
        parse_version(
            "ffmpeg version 5.1.9-0+deb12u1 Copyright (c) 2000-2026 the FFmpeg developers\nbuilt with gcc"
        ),
        Some("5.1.9-0+deb12u1".into())
    );
    assert_eq!(parse_version("nope"), None);
}

fn measured(duration_ms: u32) -> Measured {
    Measured {
        path: "o.mp4".into(),
        duration_ms,
        width: 2,
        height: 2,
        bytes: 1,
        bitrate_kbps: None,
    }
}

#[test]
fn outputs_under_97_percent_are_decode_incomplete() {
    assert!(check_complete(10_000, &[measured(9_700), measured(10_010)]).is_ok());
    let f = check_complete(10_000, &[measured(10_000), measured(9_699)]).unwrap_err();
    assert_eq!(
        (f.code, f.detail.as_str()),
        (FailureCode::Unreadable, "decode_incomplete")
    );
    assert!(check_complete(90_000, &[measured(44_000)]).is_err());
    // Nothing to compare against when the probe had no duration.
    assert!(check_complete(0, &[measured(1)]).is_ok());
}

#[tokio::test]
async fn an_image_plan_without_renditions_is_refused_before_running() {
    use mbr_ffmpeg::{Crop, Encoding, ImageSpec, Size, plan};
    let spec = ImageSpec::new(Vec::<(String, Size)>::new(), Size::new(1, 1));
    let p = plan::image(&spec, Size::new(10, 10), Crop::FULL, &Encoding::default());
    // The binaries are missing too: the refusal comes first.
    let f = missing()
        .image(&p, Path::new("/x"), Path::new("/tmp"))
        .await
        .unwrap_err();
    assert_eq!(f.code, FailureCode::ProcessingFailed);
}
