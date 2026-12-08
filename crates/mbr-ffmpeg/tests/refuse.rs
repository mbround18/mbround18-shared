//! Refusals on real ffmpeg. Built with `--features integration`.
#![cfg(feature = "integration")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_lossless
)]

mod common;

use common::*;
use mbr_ffmpeg::{FailureCode, Ffmpeg, Limits, probe};

async fn classify(path: &std::path::Path) -> Result<mbr_ffmpeg::Media, mbr_ffmpeg::Failure> {
    probe::classify(Ffmpeg::default().probe(path).await?, &Limits::default())
}

#[tokio::test]
async fn ninety_one_seconds_is_too_long_and_ninety_point_two_is_not() {
    let Some(_one) = serial().await else {
        return;
    };
    let s = Scratch::new("length");
    // Only the probe matters, so these are tiny.
    let long = s.path("91s.mp4");
    video(&long, "160x90", 10, "91", true, &[]);
    let f = classify(&long).await.unwrap_err();
    assert_eq!(f.code, FailureCode::TooLong, "{f}");
    assert!(f.detail.starts_with("duration 91"), "{f}");

    let edge = s.path("90.2s.mp4");
    video(&edge, "160x90", 10, "90.2", false, &[]);
    let m = classify(&edge).await.unwrap();
    assert!(
        m.duration_ms > 90_000 && m.duration_ms <= 90_250,
        "{} ms",
        m.duration_ms
    );
}

#[tokio::test]
async fn things_that_arent_videos_are_unreadable() {
    let Some(_one) = serial().await else {
        return;
    };
    let s = Scratch::new("not-videos");

    let text = s.path("notes.mp4");
    std::fs::write(&text, "these are not the frames you are looking for\n").unwrap();
    let f = classify(&text).await.unwrap_err();
    assert_eq!(f.code, FailureCode::Unreadable, "{f}");

    let jpeg = s.path("photo.jpg");
    generate(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=320x240",
        "-frames:v",
        "1",
        jpeg.to_str().unwrap(),
    ]);
    let renamed = s.path("photo.mov");
    std::fs::rename(&jpeg, &renamed).unwrap();
    let f = classify(&renamed).await.unwrap_err();
    assert_eq!(f.code, FailureCode::Unreadable, "{f}");

    let audio = s.path("voice-memo.mp4");
    generate(&[
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440",
        "-t",
        "3",
        "-c:a",
        "aac",
        audio.to_str().unwrap(),
    ]);
    let f = classify(&audio).await.unwrap_err();
    assert_eq!(f.code, FailureCode::Unreadable, "{f}");
    assert!(f.detail.contains("no video stream"), "{f}");
}

#[tokio::test]
async fn a_truncated_upload_with_its_index_up_front_is_decode_incomplete() {
    let Some(_one) = serial().await else {
        return;
    };
    let s = Scratch::new("truncated");
    let whole = s.path("whole.mp4");
    video(
        &whole,
        "320x180",
        30,
        "10",
        true,
        &["-movflags", "+faststart"],
    );
    let bytes = std::fs::read(&whole).unwrap();
    let cut = s.path("cut.mp4");
    std::fs::write(&cut, &bytes[..bytes.len() * 2 / 5]).unwrap();

    // It still probes as the whole clip...
    let m = classify(&cut).await.unwrap();
    assert!(m.duration_ms >= 9_900, "{} ms", m.duration_ms);
    // ...and only the output shows what's missing.
    let f = process(&cut, &s.out()).await.err().expect("refused");
    assert_eq!(
        (f.code, f.detail.as_str()),
        (FailureCode::Unreadable, "decode_incomplete"),
        "{f}"
    );
}

#[tokio::test]
async fn silence_is_taken_without_an_audio_track() {
    let Some(_one) = serial().await else {
        return;
    };
    let s = Scratch::new("silent");
    let input = s.path("silent.mp4");
    video(&input, "320x180", 30, "3", false, &[]);

    let p = process(&input, &s.out()).await.unwrap();
    assert!(!p.media.has_audio && !p.media.probe().has_audio);
    for (_, path) in &p.ladder.outputs {
        assert!(!has_audio(&ffprobe_all(path)));
    }
}

#[tokio::test]
async fn a_640x360_source_gets_one_rendition_at_its_own_size() {
    let Some(_one) = serial().await else {
        return;
    };
    let s = Scratch::new("small");
    let input = s.path("small.mp4");
    video(&input, "640x360", 30, "3", true, &[]);
    let out = s.out();

    let p = process(&input, &out).await.unwrap();
    assert_eq!(p.ladder.outputs.len(), 1);
    let (rung, path) = &p.ladder.outputs[0];
    assert_eq!(rung.ladder, 480);
    let v = video_stream(&ffprobe_all(path)).clone();
    assert_eq!(
        (v["width"].as_u64(), v["height"].as_u64()),
        (Some(640), Some(360))
    );
    assert_eq!(p.poster.size, mbr_ffmpeg::Size::new(640, 360));

    let mut files: Vec<String> = std::fs::read_dir(&out)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    files.sort();
    assert_eq!(files, ["480p.mp4", "poster.jpg"]);
}
