//! Real ffmpeg on generated inputs. Built with `--features integration`.
#![cfg(feature = "integration")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_lossless,
    clippy::case_sensitive_file_extension_comparisons
)]

mod common;

use common::*;
use mbr_ffmpeg::{Ffmpeg, Limits, plan, probe};

/// What every successful run must guarantee, whatever the input.
fn assert_outputs(p: &Processed, audio: bool) {
    let plan = plan::ladder(&p.media, &Limits::default(), &encoding());
    assert_eq!(p.ladder.outputs.len(), plan.rungs.len());
    for ((rung, path), m) in p.ladder.outputs.iter().zip(&p.measured) {
        let info = ffprobe_all(path);
        let v = video_stream(&info);
        assert_eq!(
            (
                v["width"].as_u64().unwrap() as u32,
                v["height"].as_u64().unwrap() as u32
            ),
            (rung.size.width, rung.size.height),
            "{} is not the planned size",
            path.display()
        );
        assert_eq!((m.width, m.height), (rung.size.width, rung.size.height));
        assert_eq!(v["codec_name"], "h264");
        assert_eq!(v["profile"], "High");
        assert_eq!(v["pix_fmt"], "yuv420p");
        assert_eq!(has_audio(&info), audio, "{}: audio", path.display());
        assert_clean(path);
        assert_faststart(path);
        assert!(m.bytes > 0 && m.bitrate_kbps.is_some());
        // The whole clip came through.
        assert!(m.duration_ms * 100 >= p.media.duration_ms * 97);
    }
    assert!(p.poster.path.ends_with("poster.jpg"));
    let poster = ffprobe_all(&p.poster.path);
    let v = video_stream(&poster);
    let want = plan::poster(&p.media, &Limits::default(), &encoding()).size;
    assert_eq!(
        (
            v["width"].as_u64().unwrap() as u32,
            v["height"].as_u64().unwrap() as u32
        ),
        (want.width, want.height)
    );
    assert_clean(&p.poster.path);
    // testsrc2 is bright: the first seek point is kept.
    assert!(
        p.poster.yavg.is_some_and(|y| y >= 24.0),
        "{:?}",
        p.poster.yavg
    );
}

fn sizes(p: &Processed) -> Vec<(u16, u32, u32)> {
    p.ladder
        .outputs
        .iter()
        .map(|(r, _)| (r.ladder, r.size.width, r.size.height))
        .collect()
}

#[tokio::test]
async fn landscape_1080p_with_location_tags() {
    let Some(_one) = serial().await else {
        return;
    };
    let s = Scratch::new("landscape");
    let input = s.path("land.mov");
    video(
        &input,
        "1920x1080",
        30,
        "10",
        true,
        &[
            "-movflags",
            "use_metadata_tags",
            "-metadata",
            "location=+45.5231-122.6765/",
            "-metadata",
            "com.apple.quicktime.location.ISO6709=+45.5231-122.6765/",
            "-metadata",
            "make=Apple",
            "-metadata",
            "model=iPhone 15",
        ],
    );
    // The guard: the source really does carry what must not come out.
    let source = ffprobe_all(&input).to_string();
    assert!(
        source.contains("+45.5231") && source.contains("iPhone"),
        "{source}"
    );

    let p = process(&input, &s.out()).await.unwrap();
    assert_eq!(p.media.duration_ms / 100, 100);
    assert!(p.media.has_audio);
    assert_eq!(
        sizes(&p),
        [(1080, 1920, 1080), (720, 1280, 720), (480, 854, 480)]
    );
    assert_outputs(&p, true);
}

#[tokio::test]
async fn portrait_1080x1920_without_sound() {
    let Some(_one) = serial().await else {
        return;
    };
    let s = Scratch::new("portrait");
    let input = s.path("portrait.mp4");
    video(&input, "1080x1920", 30, "10", false, &[]);

    let p = process(&input, &s.out()).await.unwrap();
    assert!(!p.media.has_audio);
    assert_eq!(
        sizes(&p),
        [(1080, 1080, 1920), (720, 720, 1280), (480, 480, 854)]
    );
    assert_outputs(&p, false);
}

#[tokio::test]
async fn a_rotation_tagged_landscape_comes_out_upright_with_no_matrix() {
    let Some(_one) = serial().await else {
        return;
    };
    let s = Scratch::new("rotated");
    let coded = s.path("coded.mp4");
    video(&coded, "1920x1080", 30, "10", true, &[]);
    let input = s.path("rotated.mov");
    rotate_90(&coded, &input);

    let source = mbr_ffmpeg::Ffmpeg::default().probe(&input).await.unwrap();
    let v = source.video.as_ref().unwrap();
    assert_eq!(
        v.rotation.unsigned_abs() % 180,
        90,
        "the input isn't rotated"
    );

    let p = process(&input, &s.out()).await.unwrap();
    assert_eq!((p.media.video.width, p.media.video.height), (1080, 1920));
    assert_eq!(
        sizes(&p),
        [(1080, 1080, 1920), (720, 720, 1280), (480, 480, 854)]
    );
    assert_outputs(&p, true);
    assert_eq!(p.poster.size, mbr_ffmpeg::Size::new(720, 1280));
}

#[tokio::test]
async fn uhd_is_brought_down_to_1080() {
    let Some(_one) = serial().await else {
        return;
    };
    let s = Scratch::new("uhd");
    let input = s.path("uhd.mp4");
    video(&input, "3840x2160", 30, "5", true, &[]);

    let p = process(&input, &s.out()).await.unwrap();
    assert_eq!(
        sizes(&p),
        [(1080, 1920, 1080), (720, 1280, 720), (480, 854, 480)]
    );
    assert_outputs(&p, true);
}

#[tokio::test]
async fn hlg_is_tone_mapped_to_sdr() {
    let Some(_one) = serial().await else {
        return;
    };
    let s = Scratch::new("hlg");
    let input = s.path("hlg.mp4");
    video(
        &input,
        "1280x720",
        30,
        "3",
        true,
        &[
            "-pix_fmt",
            "yuv420p10le",
            "-profile:v",
            "high10",
            "-color_trc",
            "arib-std-b67",
            "-color_primaries",
            "bt2020",
            "-colorspace",
            "bt2020nc",
        ],
    );

    let p = process(&input, &s.out()).await.unwrap();
    assert!(p.media.video.hdr());
    assert_eq!(sizes(&p), [(720, 1280, 720), (480, 854, 480)]);
    assert_outputs(&p, true);
    for (_, path) in &p.ladder.outputs {
        let info = ffprobe_all(path);
        let v = video_stream(&info);
        assert_ne!(v["color_transfer"], "arib-std-b67", "{v}");
    }
}

#[tokio::test]
async fn a_dark_opening_moves_the_poster_later() {
    let Some(_one) = serial().await else {
        return;
    };
    let s = Scratch::new("dark");
    let input = s.path("dark.mp4");
    generate(&[
        "-filter_complex",
        "color=black:size=320x180:rate=30:duration=3[a];\
         testsrc2=size=320x180:rate=30:duration=5[b];[a][b]concat=n=2:v=1:a=0",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
        "-threads",
        THREADS,
        input.to_str().unwrap(),
    ]);

    let p = process(&input, &s.out()).await.unwrap();
    // 1 s and 2 s (25%) are black; 4 s (50%) isn't.
    assert_eq!(p.poster.seek_ms, 4_000, "{:?}", p.poster);
    assert!(p.poster.yavg.is_some_and(|y| y >= 24.0));
    let left: Vec<_> = std::fs::read_dir(p.poster.path.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.ends_with(".jpg"))
        .collect();
    assert!(left.contains(&"poster.jpg".to_owned()));
}

#[tokio::test]
async fn sixty_fps_is_capped_at_thirty() {
    let Some(_one) = serial().await else {
        return;
    };
    let s = Scratch::new("sixty");
    let input = s.path("sixty.mp4");
    video(&input, "640x360", 60, "4", false, &[]);

    let ff = mbr_ffmpeg::Ffmpeg::default();
    let media = probe::classify(ff.probe(&input).await.unwrap(), &Limits::default()).unwrap();
    let plan = plan::ladder(&media, &Limits::default(), &encoding());
    assert!(plan.fps_cap);
    let out = s.out();
    let ladder = ff.transcode(&plan, &input, &out).await.unwrap();
    let info = ffprobe_all(&ladder.outputs[0].1);
    let frames: u64 = video_stream(&info)["nb_frames"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((118..=122).contains(&frames), "{frames} frames for 4 s");
}

/// An avatar and a banner from an iPhone photo carry none of its metadata.
#[tokio::test]
async fn profile_images_from_a_geotagged_iphone_jpeg() {
    use mbr_ffmpeg::{Crop, ImageSpec};

    let Some(_one) = serial().await else {
        return;
    };
    let s = Scratch::new("images");
    let input = s.path("IMG_0001.jpg");
    geotagged_jpeg(&input, "2016x1512");
    let raw = std::fs::read(&input).unwrap();
    for needle in [&b"Exif"[..], b"iPhone", b"com.apple"] {
        assert!(
            raw.windows(needle.len()).any(|w| w == needle),
            "fixture lacks {needle:?}"
        );
    }

    let ff = mbr_ffmpeg::Ffmpeg::default();
    let source = ff.still_size(&input).await.unwrap();
    assert_eq!(source, mbr_ffmpeg::Size::new(2016, 1512));
    for (name, spec, want) in [
        ("avatar", ImageSpec::avatar(), [(512, 512), (128, 128)]),
        ("banner", ImageSpec::banner(), [(1500, 500), (750, 250)]),
    ] {
        assert!(spec.fits(source));
        let plan = plan::image(&spec, source, Crop::FULL, &encoding());
        let out = s.0.join(name);
        std::fs::create_dir_all(&out).unwrap();
        let image = ff.image(&plan, &input, &out).await.unwrap();
        assert_eq!(image.outputs.len(), 2);
        for ((_, path), (w, h)) in image.outputs.iter().zip(want) {
            assert!(path.extension().is_some_and(|e| e == "webp"));
            let info = ffprobe_all(path);
            let v = video_stream(&info);
            assert_eq!(v["codec_name"], "webp", "{}", path.display());
            assert_eq!(
                (v["width"].as_u64().unwrap(), v["height"].as_u64().unwrap()),
                (w, h),
                "{}",
                path.display()
            );
            assert_clean(path);
            assert_no_photo_metadata(path);
        }
    }
}

#[tokio::test]
async fn clips_of_different_shapes_join_into_one_film() {
    let Some(_guard) = serial().await else { return };
    let s = Scratch::new("join");
    let (wide, tall) = (s.path("wide.mp4"), s.path("tall.mp4"));
    video(&wide, "320x180", 24, "1", true, &[]);
    video(&tall, "180x320", 30, "2", false, &[]);
    let film = s.path("film.mp4");
    let ff = Ffmpeg::default();
    let join = plan::join(plan::Size::new(320, 180), 24, &encoding());
    ff.join(&join, &[wide, tall], &film).await.unwrap();
    let made = ff.measure(&film).await.unwrap();
    assert_eq!((made.width, made.height), (320, 180));
    assert!((2900..=3100).contains(&made.duration_ms), "{made:?}");
    assert_faststart(&film);
    assert!(ff.join(&join, &[], &film).await.is_err());
}
