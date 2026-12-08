//! ffprobe JSON to facts and refusals, from captured fixtures.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

use mbr_ffmpeg::{
    Failure, FailureCode, Limits, Media, Probe, Source,
    probe::{args, check_duration, classify, parse},
};

fn fixture(name: &str) -> Source {
    let path = format!(
        "{}/tests/fixtures/probe/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    parse(&std::fs::read(path).unwrap()).unwrap()
}

/// Captured from ffprobe 6.1 (host) and 5.1.9 (bookworm) on the same files.
fn both(name: &str) -> [Source; 2] {
    let [a, b] = [
        fixture(&format!("{name}.61")),
        fixture(&format!("{name}.51")),
    ];
    assert_eq!(a, b, "{name}: ffprobe 6.1 and 5.1 disagree");
    [a, b]
}

fn accept(name: &str) -> Media {
    classify(fixture(name), &Limits::default()).unwrap()
}

fn refuse(name: &str) -> Failure {
    classify(fixture(name), &Limits::default()).unwrap_err()
}

#[test]
fn a_landscape_clip_with_sound() {
    both("land");
    let m = accept("land.51");
    assert_eq!(
        m.probe(),
        Probe {
            duration_ms: 1000,
            width: 1920,
            height: 1080,
            has_audio: true,
            video_codec: "h264".into(),
            hdr: false,
            rotation: 0,
        }
    );
    assert_eq!(m.video.fps, Some(30.0));
}

#[test]
fn rotation_from_the_display_matrix_swaps_width_and_height() {
    both("rot");
    let m = accept("rot.61");
    assert_eq!((m.video.coded_width, m.video.coded_height), (1920, 1080));
    assert_eq!((m.video.width, m.video.height), (1080, 1920));
    assert_eq!(m.video.rotation, 90);
}

fn with_video(extra: &str) -> Source {
    let json = format!(
        r#"{{"streams":[{{"codec_type":"video","codec_name":"h264","width":1920,"height":1080,
        "disposition":{{"attached_pic":0}}{extra}}}],
        "format":{{"format_name":"mov,mp4,m4a,3gp,3g2,mj2","duration":"10.000000"}}}}"#
    );
    parse(json.as_bytes()).unwrap()
}

#[test]
fn rotation_falls_back_to_the_rotate_tag_and_only_quarter_turns_swap() {
    let v = with_video(r#","tags":{"rotate":"270"}"#).video.unwrap();
    assert_eq!((v.rotation, v.width, v.height), (270, 1080, 1920));
    let v = with_video(r#","side_data_list":[{"rotation":-90}],"tags":{"rotate":"0"}"#)
        .video
        .unwrap();
    assert_eq!((v.rotation, v.width, v.height), (-90, 1080, 1920));
    let v = with_video(r#","side_data_list":[{"rotation":180}]"#)
        .video
        .unwrap();
    assert_eq!((v.rotation, v.width, v.height), (180, 1920, 1080));
    let v = with_video(r#","side_data_list":[{"rotation":-180}]"#)
        .video
        .unwrap();
    assert_eq!((v.width, v.height), (1920, 1080));
}

#[test]
fn hlg_is_hdr() {
    both("hdr");
    let m = accept("hdr.51");
    assert!(m.video.hdr() && m.probe().hdr);
    assert_eq!(m.video.color_primaries.as_deref(), Some("bt2020"));
    assert_eq!(m.video.fps, Some(60.0));
    assert!(!m.has_audio);
    let pq = with_video(r#","color_transfer":"smpte2084""#);
    assert!(pq.video.unwrap().hdr());
    let sdr = with_video(r#","color_transfer":"bt709""#);
    assert!(!sdr.video.unwrap().hdr());
}

#[test]
fn webm_vp9_is_taken() {
    both("vp9");
    let m = accept("vp9.61");
    assert_eq!(
        (m.container.as_str(), m.video.codec.as_str()),
        ("matroska,webm", "vp9")
    );
}

#[test]
fn duration_is_the_largest_of_format_and_streams() {
    let json = br#"{"streams":[
        {"codec_type":"video","codec_name":"h264","width":2,"height":2,"duration":"90.100000"},
        {"codec_type":"audio","codec_name":"aac","duration":"90.260000"}],
        "format":{"format_name":"mov,mp4,m4a,3gp,3g2,mj2","duration":"N/A"}}"#;
    assert_eq!(parse(json).unwrap().duration_ms, 90_260);
}

#[test]
fn an_unknown_duration_is_zero_not_a_refusal() {
    let json = br#"{"streams":[{"codec_type":"video","codec_name":"vp8","width":640,"height":480}],
        "format":{"format_name":"matroska,webm"}}"#;
    let m = classify(parse(json).unwrap(), &Limits::default()).unwrap();
    assert_eq!(m.duration_ms, 0);
}

#[test]
fn a_jpeg_renamed_mov_is_unreadable() {
    both("pic");
    let f = refuse("pic.61");
    assert_eq!(f.code, FailureCode::Unreadable);
    assert!(f.detail.contains("jpeg_pipe"), "{f}");
}

#[test]
fn audio_only_mp4_is_unreadable() {
    both("audio");
    let f = refuse("audio.51");
    assert_eq!(f.code, FailureCode::Unreadable);
    assert!(f.detail.contains("no video stream"));
}

#[test]
fn cover_art_is_not_a_video_stream() {
    let json = br#"{"streams":[
        {"codec_type":"audio","codec_name":"aac"},
        {"codec_type":"video","codec_name":"mjpeg","width":600,"height":600,"disposition":{"attached_pic":1}}],
        "format":{"format_name":"mov,mp4,m4a,3gp,3g2,mj2","duration":"30.0"}}"#;
    let f = classify(parse(json).unwrap(), &Limits::default()).unwrap_err();
    assert_eq!(f.code, FailureCode::Unreadable);
}

#[test]
fn a_codec_off_the_allowlist_is_unsupported() {
    both("mjpeg");
    assert_eq!(refuse("mjpeg.61").code, FailureCode::UnsupportedFormat);
}

#[test]
fn refusals_come_in_order() {
    // Wrong container and a bad codec and too long: the container wins.
    let json = br#"{"streams":[{"codec_type":"video","codec_name":"gif","width":2,"height":2}],
        "format":{"format_name":"gif","duration":"500.0"}}"#;
    let f = classify(parse(json).unwrap(), &Limits::default()).unwrap_err();
    assert_eq!(f.code, FailureCode::Unreadable);
    // A bad codec and too long: the codec wins.
    let json = br#"{"streams":[{"codec_type":"video","codec_name":"mjpeg","width":2,"height":2}],
        "format":{"format_name":"mov,mp4,m4a,3gp,3g2,mj2","duration":"500.0"}}"#;
    let f = classify(parse(json).unwrap(), &Limits::default()).unwrap_err();
    assert_eq!(f.code, FailureCode::UnsupportedFormat);
}

#[test]
fn too_long_is_past_the_tolerance_not_the_ceiling() {
    let limits = Limits::default();
    let at = |secs: &str| {
        let json = format!(
            r#"{{"streams":[{{"codec_type":"video","codec_name":"h264","width":2,"height":2}}],
            "format":{{"format_name":"mov,mp4,m4a,3gp,3g2,mj2","duration":"{secs}"}}}}"#
        );
        classify(parse(json.as_bytes()).unwrap(), &limits)
    };
    assert!(at("90.020000").is_ok());
    assert!(at("90.250000").is_ok());
    let f = at("90.251000").unwrap_err();
    assert_eq!(f.code, FailureCode::TooLong);
    assert_eq!(at("91.2").unwrap_err().detail, "duration 91.2 s");

    let shrunk = Limits {
        max_duration_ms: 5_000,
        duration_tolerance_ms: 0,
        ..Limits::default()
    };
    assert!(check_duration(5_001, &shrunk).is_err());
    assert!(check_duration(5_000, &shrunk).is_ok());
}

#[test]
fn output_that_isnt_ffprobe_json_is_unreadable() {
    assert_eq!(parse(b"").unwrap_err().code, FailureCode::Unreadable);
    assert_eq!(parse(b"{}").unwrap().video, None);
}

#[test]
fn the_arguments_name_the_file_last() {
    let a = args(Path::new("/tmp/x/original"));
    assert_eq!(a.last().unwrap(), "/tmp/x/original");
    assert!(a.iter().any(|s| s == "json"));
}
