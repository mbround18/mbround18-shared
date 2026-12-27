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
    let join = small(vec![plan::Cut::new(1_000), plan::Cut::new(2_000)]);
    ff.join(&join, &[wide, tall], &film).await.unwrap();
    let made = ff.measure(&film).await.unwrap();
    assert_eq!((made.width, made.height), (320, 180));
    assert!((2900..=3100).contains(&made.duration_ms), "{made:?}");
    assert_faststart(&film);
    assert!(ff.join(&join, &[], &film).await.is_err());
}

fn small(cuts: Vec<plan::Cut>) -> plan::JoinPlan {
    plan::join(plan::Size::new(320, 180), 24, &encoding(), cuts)
}

fn lavfi(source: &str, path: &std::path::Path) {
    let made = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", source])
        .arg(path)
        .status()
        .unwrap();
    assert!(made.success());
}

/// The average brightness of the frame at a moment, 0 to 255.
fn brightness(film: &std::path::Path, at: &str) -> f64 {
    let out = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-ss", at, "-i"])
        .arg(film)
        .args(["-frames:v", "1", "-vf", "scale=1:1:flags=area,format=rgb24"])
        .args(["-f", "rawvideo", "-"])
        .output()
        .unwrap();
    f64::from(out.stdout[0])
}

#[tokio::test]
async fn a_film_with_every_effect_shows_them_when_the_plan_says() {
    let Some(_guard) = serial().await else { return };
    let s = Scratch::new("effects");
    let (dim, light, title, film) = (
        s.path("dim.mp4"),
        s.path("light.mp4"),
        // A name with a percent sign, which ffmpeg would take for a numbered sequence.
        s.path("title%d.png"),
        s.path("film.mp4"),
    );
    lavfi("color=0x404040:s=320x180:r=24:d=1", &dim);
    lavfi("color=0xc0c0c0:s=320x180:r=24:d=2", &light);
    let plain = s.path("title.png");
    lavfi("color=white:s=320x180:d=0.04,format=rgba", &plain);
    std::fs::rename(&plain, &title).unwrap();
    let mut slow = plan::Cut::new(1_000);
    slow.speed = 50;
    slow.hold_ms = 500;
    slow.entry = plan::Entry::Black;
    let mut hit = plan::Cut::new(2_000);
    hit.hit_ms = Some(1_000);
    let mut dissolve = plan::Cut::new(1_000);
    dissolve.entry = plan::Entry::Dissolve;
    let mut black = plan::Cut::new(2_000);
    black.entry = plan::Entry::Black;
    let mut titled = plan::Cut::new(1_000);
    titled.title = Some(title);
    titled.length_ms = 2_000;
    let join = small(vec![slow, hit, dissolve, black, titled]);
    assert_eq!(join.starts_ms(), [0, 2_500, 4_500, 5_500, 7_500, 9_500]);
    let ff = Ffmpeg::default();
    let clips = [dim.clone(), light.clone(), dim.clone(), light, dim];
    ff.join(&join, &clips, &film).await.unwrap();
    let made = ff.measure(&film).await.unwrap();
    assert!((9_450..=9_550).contains(&made.duration_ms), "{made:?}");

    let at = |t: &str| brightness(&film, t);
    let near = |t: &str, want: f64| {
        let seen = at(t);
        assert!((seen - want).abs() < 14.0, "at {t}: {seen}, not {want}");
    };
    near("0", 0.0); // out of black
    near("2", 64.0); // slowed, then held
    near("3", 192.0);
    assert!(at("3.5") > 235.0, "no flash");
    near("4.3", 192.0); // over again
    near("4.75", 128.0); // half way through the dissolve
    near("5.3", 25.0); // going down to black
    near("5.5", 0.0);
    near("6.5", 192.0);
    near("8.5", 255.0); // the title
    near("9.45", 64.0); // which has gone before the end

    assert!(ff.join(&join, &clips[..2], &film).await.is_err());
}

#[tokio::test]
async fn a_camera_moves_and_a_whip_brings_in_the_next_clip() {
    let Some(_guard) = serial().await else { return };
    let s = Scratch::new("camera");
    let (halves, light, film) = (
        s.path("halves.mp4"),
        s.path("light.mp4"),
        s.path("film.mp4"),
    );
    // Black, with a white band at the right that a pan to the right brings in.
    lavfi(
        "color=black:s=320x180:r=24:d=2,drawbox=x=280:w=40:h=180:color=white:t=fill",
        &halves,
    );
    lavfi("color=white:s=320x180:r=24:d=1", &light);
    let mut pan = plan::Cut::new(2_000);
    pan.camera = plan::Camera::PanRight;
    let mut whip = plan::Cut::new(1_000);
    whip.entry = plan::Entry::Whip;
    let ff = Ffmpeg::default();
    ff.join(&small(vec![pan, whip]), &[halves, light], &film)
        .await
        .unwrap();
    let made = ff.measure(&film).await.unwrap();
    assert_eq!((made.width, made.height), (320, 180));
    assert!((2_950..=3_050).contains(&made.duration_ms), "{made:?}");
    let (start, end) = (brightness(&film, "0"), brightness(&film, "1.9"));
    // The one-pixel average is rough on an uneven picture, but nothing is white at the start.
    assert!(start < 2.0 && end > 12.0, "{start}, then {end}");
    let (during, after) = (brightness(&film, "2.12"), brightness(&film, "2.5"));
    assert!(
        (60.0..245.0).contains(&during) && after > 250.0,
        "{during}, then {after}"
    );
}

#[tokio::test]
async fn every_made_sound_can_be_heard_when_the_plan_says() {
    use plan::{Ambience, Bed, Cue, Effect};
    let Some(_guard) = serial().await else { return };
    let s = Scratch::new("sounds");
    let (clip, film) = (s.path("clip.mp4"), s.path("film.mp4"));
    video(&clip, "320x180", 24, "4", false, &[]);
    let ff = Ffmpeg::default();
    let beds = [Bed::Rain, Bed::Wind, Bed::Fire, Bed::Engine, Bed::Hum];
    let effects = [
        Effect::Click,
        Effect::Whoosh,
        Effect::Engine,
        Effect::Beep,
        Effect::Thunder,
    ];
    let sounds = beds
        .map(|bed| mbr_ffmpeg::Soundtrack {
            ambience: vec![Ambience {
                bed,
                from_ms: 1_500,
                to_ms: 3_500,
            }],
            ..Default::default()
        })
        .into_iter()
        .chain(effects.map(|effect| mbr_ffmpeg::Soundtrack {
            effects: vec![Cue {
                effect,
                at_ms: 1_500,
            }],
            ..Default::default()
        }));
    for sound in sounds {
        ff.mix(&plan::mix(4_000), &clip, &sound, &film)
            .await
            .unwrap();
        let before = volume(&film, "0.2", "1.4", "anull");
        let during = volume(&film, "1.5", "2.5", "anull");
        assert!(
            during > -50.0 && during < -10.0 && during > before + 20.0,
            "{sound:?}: {before}, then {during}"
        );
    }
}

#[tokio::test]
async fn a_hit_can_be_heard() {
    let Some(_guard) = serial().await else { return };
    let s = Scratch::new("boom");
    let (clip, film) = (s.path("clip.mp4"), s.path("film.mp4"));
    video(&clip, "320x180", 24, "4", false, &[]);
    let sound = mbr_ffmpeg::Soundtrack {
        hits: vec![2_000],
        ..Default::default()
    };
    let ff = Ffmpeg::default();
    ff.mix(&plan::mix(4_000), &clip, &sound, &film)
        .await
        .unwrap();
    let before = loudness(&film, 60, "0.5", "1.8");
    let boom = loudness(&film, 60, "2.05", "2.5");
    assert!(
        boom > -30.0 && boom > before + 30.0,
        "{before}, then {boom}"
    );
}

/// One tone, `secs` long.
fn tone(path: &std::path::Path, hz: u32, secs: &str) {
    let made = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
        .arg(format!("sine=frequency={hz}:duration={secs}"))
        .arg(path)
        .status()
        .unwrap();
    assert!(made.success());
}

/// The mean volume around `hz` between two moments, in dB.
fn loudness(path: &std::path::Path, hz: u32, from: &str, to: &str) -> f64 {
    let band = format!("bandpass=f={hz}:width_type=h:w=60");
    volume(path, from, to, &format!("{band},{band}"))
}

/// The mean volume of what `filter` leaves between two moments, in dB.
fn volume(path: &std::path::Path, from: &str, to: &str, filter: &str) -> f64 {
    let out = std::process::Command::new("ffmpeg")
        .args(["-hide_banner", "-nostats", "-i"])
        .arg(path)
        .arg("-af")
        .arg(format!("atrim={from}:{to},{filter},volumedetect"))
        .args(["-vn", "-f", "null", "-"])
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&out.stderr).into_owned();
    let mean = log
        .split("mean_volume: ")
        .nth(1)
        .and_then(|rest| rest.split(' ').next())
        .unwrap_or_else(|| panic!("{log}"));
    mean.parse().unwrap()
}

#[tokio::test]
async fn a_film_gets_music_that_dips_under_a_line() {
    let Some(_guard) = serial().await else { return };
    let s = Scratch::new("mix");
    let (clip, silent, music, line, film) = (
        s.path("clip.mp4"),
        s.path("silent.mp4"),
        s.path("music.mp3"),
        s.path("line.wav"),
        s.path("film.mp4"),
    );
    video(&clip, "320x180", 24, "2", false, &[]);
    // Shorter than the film, so it has to repeat.
    tone(&music, 300, "3");
    tone(&line, 2000, "2");
    let ff = Ffmpeg::default();
    let mut held = plan::Cut::new(2_000);
    held.hold_ms = 4_000;
    let join = small(vec![plan::Cut::new(2_000), held]);
    ff.join(&join, &[clip.clone(), clip], &silent)
        .await
        .unwrap();
    let length = ff.measure(&silent).await.unwrap().duration_ms;
    assert!((7_900..=8_100).contains(&length), "{length}");

    let sound = mbr_ffmpeg::Soundtrack {
        music: Some(music),
        lines: vec![mbr_ffmpeg::Line {
            path: line,
            at_ms: 3_000,
        }],
        ..Default::default()
    };
    ff.mix(&plan::mix(length), &silent, &sound, &film)
        .await
        .unwrap();
    let made = ff.measure(&film).await.unwrap();
    assert!((7_900..=8_150).contains(&made.duration_ms), "{made:?}");
    let info = ffprobe_all(&film);
    assert!(has_audio(&info));
    assert_eq!(video_stream(&info)["codec_name"], "h264");
    assert_clean(&film);
    assert_faststart(&film);

    let open = loudness(&film, 300, "1.5", "2.8");
    let under = loudness(&film, 300, "3.5", "4.8");
    assert!(under < open - 6.0, "music at {open} dB, {under} under it");
    assert!(loudness(&film, 2000, "3.5", "4.8") > under + 6.0);
    // Back up after the line, though the music has started over by now, and out at the end.
    assert!(loudness(&film, 300, "6", "6.5") > under + 3.0);
    assert!(loudness(&film, 300, "7.8", "8") < open - 10.0);

    assert!(
        ff.mix(
            &plan::mix(length),
            &silent,
            &mbr_ffmpeg::Soundtrack::default(),
            &film
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn only_recordings_have_a_length() {
    let Some(_guard) = serial().await else { return };
    let s = Scratch::new("sound-length");
    let ff = Ffmpeg::default();
    for name in ["a.wav", "a.mp3", "a.flac", "a.ogg", "a.m4a"] {
        let path = s.path(name);
        tone(&path, 440, "2");
        let ms = ff.sound_length(&path).await.unwrap();
        assert!((1_950..=2_150).contains(&ms), "{name}: {ms}");
    }
    let silent = s.path("silent.mp4");
    video(&silent, "320x180", 24, "1", false, &[]);
    // Playlists that name a real recording next to them, dressed up as MP3s.
    let (hls, concat, text) = (s.path("hls.mp3"), s.path("concat.mp3"), s.path("text.mp3"));
    std::fs::write(
        &hls,
        "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXTINF:2,\na.wav\n#EXT-X-ENDLIST\n",
    )
    .unwrap();
    std::fs::write(&concat, "ffconcat version 1.0\nfile a.wav\n").unwrap();
    std::fs::write(&text, "not a tune").unwrap();
    for path in [silent, hls, concat, text] {
        let refused = ff.sound_length(&path).await.unwrap_err();
        assert_eq!(
            refused.code,
            mbr_ffmpeg::FailureCode::Unreadable,
            "{}",
            path.display()
        );
    }
}

#[tokio::test]
async fn sound_is_decoded_to_samples() {
    let Some(_guard) = serial().await else { return };
    let s = Scratch::new("decode-sound");
    let ff = Ffmpeg::default();
    for name in ["a.wav", "a.mp3", "a.ogg", "a.m4a"] {
        let path = s.path(name);
        tone(&path, 440, "2");
        let all = ff
            .decode_sound(&path, 8000, std::time::Duration::from_secs(60))
            .await
            .unwrap();
        assert!(
            (15_600..=17_200).contains(&all.len()),
            "{name}: {}",
            all.len()
        );
        assert!(all.iter().any(|v| v.abs() > 0.01));
        let start = ff
            .decode_sound(&path, 8000, std::time::Duration::from_millis(500))
            .await
            .unwrap();
        assert!(start.len() <= 4000, "{name}: {}", start.len());
    }
    let playlist = s.path("list.mp3");
    std::fs::write(&playlist, "ffconcat version 1.0\nfile a.wav\n").unwrap();
    for path in [playlist, s.path("missing.wav")] {
        let refused = ff
            .decode_sound(&path, 8000, std::time::Duration::from_secs(1))
            .await
            .unwrap_err();
        assert_eq!(refused.code, mbr_ffmpeg::FailureCode::Unreadable);
    }
}
