//! Spec 024 US1: a clip's length as a duration, and looping by cross-fade. CPU only.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use bytes::Bytes;
use mbr_videogen::{ClipPlan, GeneratedClip, VideoError, VideoRequest, crossfade_loop};

fn req() -> VideoRequest {
    VideoRequest::new("x", 768, 512, 97, 1 << 20)
}

fn plan(r: &VideoRequest) -> ClipPlan {
    r.plan().unwrap()
}

#[test]
fn a_plain_request_keeps_its_exact_frame_count() {
    let p = plan(&req());
    assert_eq!(
        (p.keep, p.crossfade, p.make_at_least, p.strict),
        (97, 0, 97, true)
    );
    assert_eq!(p.result_frames(97), 97);
}

#[test]
fn a_duration_rounds_up_to_whole_frames() {
    let r = req().with_duration(Duration::from_secs(10));
    assert_eq!(r.frames, 240, "with_duration also sets frames");
    let p = plan(&r);
    assert_eq!(
        (p.keep, p.crossfade, p.make_at_least, p.strict),
        (240, 0, 240, false)
    );
    // 10.03 s at 24 fps is 240.72 frames: at least that long means 241.
    assert_eq!(
        plan(&req().with_duration(Duration::from_millis(10_030))).keep,
        241
    );
    // The duration is read at the request's frame rate, whichever order the builders ran in.
    let r = req().with_duration(Duration::from_secs(2)).with_fps(12);
    assert_eq!(plan(&r).keep, 24);
}

#[test]
fn the_tavern_loop_plans_265_frames_for_a_ten_second_result() {
    let r = req()
        .with_duration(Duration::from_secs(10))
        .with_loop(Duration::from_secs(1));
    let p = plan(&r);
    assert_eq!(
        (p.keep, p.crossfade, p.make_at_least, p.strict),
        (240, 24, 264, false)
    );
    // LTX rounds 264 up to 265 (8k + 1); the result keeps 265 − 24.
    assert_eq!(p.result_frames(265), 241);
}

#[test]
fn a_loop_on_a_frame_count_keeps_that_many_frames() {
    let p = plan(&req().with_loop(Duration::from_millis(500)));
    assert_eq!(
        (p.keep, p.crossfade, p.make_at_least, p.strict),
        (97, 12, 109, false)
    );
}

#[test]
fn bad_lengths_and_loops_are_refused_before_any_work() {
    let invalid = |r: VideoRequest, field| assert_eq!(r.plan(), Err(VideoError::Invalid(field)));
    invalid(req().with_duration(Duration::ZERO), "duration");
    invalid(req().with_loop(Duration::ZERO), "loop");
    // Under half a frame at 24 fps rounds to no cross-fade at all.
    invalid(req().with_loop(Duration::from_millis(10)), "loop");
    // A cross-fade longer than half of what is made.
    invalid(
        req()
            .with_duration(Duration::from_secs(1))
            .with_loop(Duration::from_secs(2)),
        "loop",
    );
    invalid(
        req().with_duration(Duration::from_secs(u64::MAX)),
        "duration",
    );
    // validate() reports the same.
    assert_eq!(
        req().with_loop(Duration::ZERO).validate(),
        Err(VideoError::Invalid("loop"))
    );
}

/// Frames of one pixel (3 bytes) with the given grey levels.
fn greys(levels: &[u8]) -> Vec<Vec<u8>> {
    levels.iter().map(|&g| vec![g; 3]).collect()
}

#[test]
fn the_blend_weights_follow_fr_004() {
    // 10 frames, cross-fade 3: keep 7; frame i < 3 is src[i]·(i+1)/4 + src[7+i]·(3−i)/4.
    let src = greys(&[0, 10, 20, 30, 40, 50, 60, 200, 200, 200]);
    let out = crossfade_loop(&src, 3);
    assert_eq!(out.len(), 7);
    let firsts: Vec<u8> = out.iter().map(|f| f[0]).collect();
    // i=0: 0·0.25 + 200·0.75 = 150; i=1: 10·0.5 + 200·0.5 = 105; i=2: 20·0.75 + 200·0.25 = 65.
    assert_eq!(firsts, vec![150, 105, 65, 30, 40, 50, 60]);
    assert!(
        out.iter()
            .all(|f| f.len() == 3 && f[0] == f[1] && f[1] == f[2])
    );
}

#[test]
fn a_clip_that_already_repeats_passes_through_unchanged() {
    // If the made frames repeat with the result's period (src[n−N+i] == src[i]), the blend
    // changes nothing and the seam is exactly the clip's own step from its last frame to its
    // first: a perfect loop stays perfect.
    let period: Vec<u8> = (0..32).map(|i| (i * 7) % 251).collect();
    let made: Vec<u8> = period.iter().chain(&period[..8]).copied().collect();
    let out = crossfade_loop(&greys(&made), 8);
    assert_eq!(out, greys(&period));
}

#[test]
fn no_cross_fade_returns_the_frames_unchanged() {
    let src = greys(&[1, 2, 3]);
    assert_eq!(crossfade_loop(&src, 0), src);
}

#[test]
fn a_clip_reports_its_length() {
    let clip = GeneratedClip {
        bytes: Bytes::new(),
        content_type: "video/mp4",
        frames: 241,
        fps: 24,
        width: 768,
        height: 512,
        seed: 0,
        raw_frames: None,
        tier: None,
        model: String::new(),
    };
    assert_eq!(clip.duration(), Duration::from_nanos(10_041_666_666));
}
