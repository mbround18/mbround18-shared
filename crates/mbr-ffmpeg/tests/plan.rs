//! Ladder, poster and image plans: sizes, filter graphs and arguments.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::case_sensitive_file_extension_comparisons
)]

use std::{ffi::OsString, path::Path};

use mbr_ffmpeg::{
    Limits, Media, Video,
    plan::{
        Ambience, Bed, Camera, Crop, Cue, Cut, Effect, Encoding, Entry, ImageSpec, Rect, Size, fit,
        image, join, ladder, mix, poster, seek_points,
    },
};

fn media(width: u32, height: u32) -> Media {
    Media {
        container: "mov,mp4,m4a,3gp,3g2,mj2".into(),
        duration_ms: 70_000,
        has_audio: true,
        video: Video {
            codec: "h264".into(),
            coded_width: width,
            coded_height: height,
            rotation: 0,
            width,
            height,
            fps: Some(30.0),
            color_transfer: None,
            color_primaries: None,
            color_space: None,
        },
    }
}

fn sizes(m: &Media) -> Vec<(u16, String)> {
    ladder(m, &Limits::default(), &Encoding::default())
        .rungs
        .iter()
        .map(|r| (r.ladder, r.size.to_string()))
        .collect()
}

fn rungs(list: &[(u16, &str)]) -> Vec<(u16, String)> {
    list.iter().map(|(l, s)| (*l, (*s).to_owned())).collect()
}

#[test]
fn landscape_1080p_gets_the_full_ladder() {
    assert_eq!(
        sizes(&media(1920, 1080)),
        rungs(&[(1080, "1920x1080"), (720, "1280x720"), (480, "854x480")])
    );
}

#[test]
fn portrait_stays_portrait() {
    assert_eq!(
        sizes(&media(1080, 1920)),
        rungs(&[(1080, "1080x1920"), (720, "720x1280"), (480, "480x854")])
    );
}

#[test]
fn a_rotated_source_is_planned_from_its_displayed_size() {
    let mut m = media(1080, 1920);
    m.video.coded_width = 1920;
    m.video.coded_height = 1080;
    m.video.rotation = -90;
    assert_eq!(sizes(&m)[2], (480, "480x854".to_owned()));
}

#[test]
fn uhd_comes_down_to_1080() {
    assert_eq!(
        sizes(&media(3840, 2160)),
        rungs(&[(1080, "1920x1080"), (720, "1280x720"), (480, "854x480")])
    );
}

#[test]
fn a_small_source_is_never_upscaled_and_encoded_once() {
    assert_eq!(sizes(&media(640, 360)), rungs(&[(480, "640x360")]));
    assert_eq!(sizes(&media(460, 800)), rungs(&[(480, "460x800")]));
}

#[test]
fn a_source_between_steps_keeps_its_own_size_once() {
    assert_eq!(
        sizes(&media(960, 540)),
        rungs(&[(720, "960x540"), (480, "854x480")])
    );
}

#[test]
fn odd_sizes_come_out_even() {
    for (w, h) in [(1921, 1081), (1081, 1921), (641, 361), (459, 799), (3, 3)] {
        for r in ladder(&media(w, h), &Limits::default(), &Encoding::default()).rungs {
            assert_eq!(r.size.width % 2, 0, "{w}x{h} -> {}", r.size);
            assert_eq!(r.size.height % 2, 0, "{w}x{h} -> {}", r.size);
            assert!(r.size.short_side() <= u32::from(r.ladder));
            assert!(r.size.width <= w && r.size.height <= h, "{w}x{h} upscaled");
        }
    }
    assert_eq!(sizes(&media(641, 361)), rungs(&[(480, "640x360")]));
    assert_eq!(fit(Size::new(1921, 1081), 1080), Size::new(1920, 1080));
    assert_eq!(fit(Size::new(1081, 1921), 720), Size::new(720, 1280));
}

#[test]
fn rate_control_per_step() {
    let plan = ladder(&media(1920, 1080), &Limits::default(), &Encoding::default());
    let rc: Vec<_> = plan
        .rungs
        .iter()
        .map(|r| (r.crf, r.maxrate, r.bufsize))
        .collect();
    assert_eq!(
        rc,
        [(22, "6M", "12M"), (22, "3M", "6M"), (23, "1200k", "2400k")]
    );
}

#[test]
fn a_shrunken_ladder_is_obeyed() {
    let limits = Limits {
        ladder: vec![360, 240],
        max_short_side: 360,
        ..Limits::default()
    };
    let plan = ladder(&media(1920, 1080), &limits, &Encoding::default());
    let got: Vec<_> = plan.rungs.iter().map(|r| (r.ladder, r.size)).collect();
    assert_eq!(
        got,
        [(360, Size::new(640, 360)), (240, Size::new(426, 240))]
    );
}

#[test]
fn frame_rate_is_capped_only_above_31() {
    let mut m = media(1920, 1080);
    m.video.fps = Some(60.0);
    let plan = ladder(&m, &Limits::default(), &Encoding::default());
    assert!(
        plan.fps_cap
            && plan
                .filter_complex()
                .contains("format=yuv420p,fps=30,split=3")
    );
    m.video.fps = Some(30_000.0 / 1001.0);
    assert!(!ladder(&m, &Limits::default(), &Encoding::default()).fps_cap);
    m.video.fps = Some(31.0);
    assert!(!ladder(&m, &Limits::default(), &Encoding::default()).fps_cap);
}

#[test]
fn the_split_graph() {
    let plan = ladder(&media(1920, 1080), &Limits::default(), &Encoding::default());
    assert_eq!(
        plan.filter_complex(),
        "[0:v:0]scale=1920:1080,format=yuv420p,split=3[s0][s1][s2];\
         [s0]setsar=1[v1080];[s1]scale=1280:720,setsar=1[v720];[s2]scale=854:480,setsar=1[v480]"
    );
    let one = ladder(&media(640, 360), &Limits::default(), &Encoding::default());
    assert_eq!(
        one.filter_complex(),
        "[0:v:0]scale=640:360,format=yuv420p,setsar=1[v480]"
    );
}

#[test]
fn hdr_is_tone_mapped_once_before_the_split() {
    let mut m = media(3840, 2160);
    m.video.color_transfer = Some("arib-std-b67".into());
    m.video.color_primaries = Some("bt2020".into());
    m.video.color_space = Some("bt2020nc".into());
    let graph = ladder(&m, &Limits::default(), &Encoding::default()).filter_complex();
    assert!(graph.starts_with(
        "[0:v:0]scale=1920:1080,zscale=tin=arib-std-b67:min=bt2020nc:pin=bt2020:rin=tv:t=linear:npl=100,\
         format=gbrpf32le,tonemap=tonemap=hable:desat=0,\
         zscale=p=bt709:t=bt709:m=bt709:r=tv:d=none,format=yuv420p,split=3"
    ), "{graph}");
    assert_eq!(graph.matches("tonemap=tonemap").count(), 1);

    // Whatever ffprobe says, only known names reach the graph.
    m.video.color_transfer = Some("smpte2084".into());
    m.video.color_primaries = Some("x:y=z,evil".into());
    let graph = ladder(&m, &Limits::default(), &Encoding::default()).filter_complex();
    assert!(graph.contains("tin=smpte2084:min=bt2020nc:pin=bt2020:"));
    assert!(!graph.contains("evil"));
}

fn strings(a: Vec<OsString>) -> Vec<String> {
    a.into_iter().map(|s| s.into_string().unwrap()).collect()
}

#[test]
fn the_ladder_arguments() {
    let plan = ladder(&media(1920, 1080), &Limits::default(), &Encoding::default());
    let a = strings(plan.args(Path::new("/w/in/original"), Path::new("/w/out")));
    let head = [
        "-hide_banner",
        "-nostdin",
        "-loglevel",
        "error",
        "-nostats",
        "-progress",
        "pipe:1",
        "-y",
        "-i",
        "/w/in/original",
        "-filter_complex",
    ];
    assert_eq!(&a[..head.len()], head);
    let first_output: Vec<&str> = a[head.len() + 1..]
        .iter()
        .take_while(|s| !s.ends_with(".mp4"))
        .map(String::as_str)
        .collect();
    assert_eq!(
        first_output,
        [
            "-map",
            "[v1080]",
            "-c:v",
            "libx264",
            "-preset",
            "faster",
            "-profile:v",
            "high",
            "-pix_fmt",
            "yuv420p",
            "-x264-params",
            "aq-mode=3",
            "-force_key_frames",
            "expr:gte(t,n_forced*2)",
            "-fps_mode",
            "vfr",
            "-crf",
            "22",
            "-maxrate",
            "6M",
            "-bufsize",
            "12M",
            "-map",
            "0:a:0",
            "-c:a",
            "aac",
            "-b:a",
            "128k",
            "-ac",
            "2",
            "-ar",
            "48000",
            "-map_metadata",
            "-1",
            "-map_chapters",
            "-1",
            "-sn",
            "-dn",
            "-movflags",
            "+faststart",
            "-t",
            "90.500",
        ]
    );
    let outputs: Vec<&String> = a.iter().filter(|s| s.ends_with(".mp4")).collect();
    assert_eq!(
        outputs,
        ["/w/out/1080p.mp4", "/w/out/720p.mp4", "/w/out/480p.mp4"]
    );
    assert_eq!(a.iter().filter(|s| *s == "-map_metadata").count(), 3);
}

#[test]
fn silence_is_dropped_and_threads_and_preset_are_passed() {
    let mut m = media(1920, 1080);
    m.has_audio = false;
    let enc = Encoding {
        preset: "ultrafast".into(),
        threads: Some(4),
    };
    let a = strings(ladder(&m, &Limits::default(), &enc).args(Path::new("i"), Path::new("o")));
    assert_eq!(a.iter().filter(|s| *s == "-an").count(), 3);
    assert!(!a.iter().any(|s| s == "0:a:0"));
    assert_eq!(a.iter().filter(|s| *s == "ultrafast").count(), 3);
    // Once for decoding, once per encoder.
    assert_eq!(a.iter().filter(|s| *s == "-threads").count(), 4);
    let i = a.iter().position(|s| s == "-i").unwrap();
    assert_eq!(&a[i - 2..i], ["-threads", "4"]);
}

#[test]
fn poster_seek_points() {
    assert_eq!(seek_points(70_000), [7_000, 17_500, 35_000, 52_500]);
    assert_eq!(seek_points(5_000), [1_000, 1_250, 2_500, 3_750]);
    assert_eq!(seek_points(1_200), [0, 300, 600, 900]);
    assert_eq!(seek_points(0), [1_000]);
}

#[test]
fn the_poster_is_720_short_side_and_carries_nothing() {
    let plan = poster(&media(1080, 1920), &Limits::default(), &Encoding::default());
    assert_eq!(plan.size, Size::new(720, 1280));
    let a = strings(plan.args(7_000, Path::new("/in"), Path::new("/out/p.jpg")));
    assert_eq!(&a[5..9], ["-ss", "7.000", "-i", "/in"]);
    let vf = &a[a.iter().position(|s| s == "-vf").unwrap() + 1];
    assert_eq!(
        vf,
        "scale=720:1280,format=yuv420p,thumbnail=n=30,setsar=1,signalstats,\
         metadata=mode=print:key=lavfi.signalstats.YAVG:file='pipe\\:2',format=yuvj420p"
    );
    for flag in ["-map_metadata", "+bitexact", "image2"] {
        assert!(a.iter().any(|s| s == flag), "{flag}");
    }
    assert_eq!(a.last().unwrap(), "/out/p.jpg");
    let small = poster(&media(640, 360), &Limits::default(), &Encoding::default());
    assert_eq!(small.size, Size::new(640, 360));
}

#[test]
fn an_avatar_is_trimmed_to_a_centred_square() {
    let p = image(
        &ImageSpec::avatar(),
        Size::new(4032, 3024),
        Crop::FULL,
        &Encoding::default(),
    );
    assert_eq!(
        p.crop,
        Rect {
            x: 504,
            y: 0,
            width: 3024,
            height: 3024
        }
    );
    let names: Vec<_> = p
        .renditions
        .iter()
        .map(|(n, s)| (n.as_str(), s.to_string()))
        .collect();
    assert_eq!(
        names,
        [("512", "512x512".into()), ("128", "128x128".into())]
    );
}

#[test]
fn a_banner_crop_keeps_three_to_one_inside_the_choice() {
    let crop = Crop {
        x: 0.1,
        y: 0.2,
        w: 0.8,
        h: 0.5,
    };
    let p = image(
        &ImageSpec::banner(),
        Size::new(3000, 2000),
        crop,
        &Encoding::default(),
    );
    // 2400x1000 chosen: too tall for 3:1, so 2400x800 about its centre.
    assert_eq!(
        p.crop,
        Rect {
            x: 300,
            y: 500,
            width: 2400,
            height: 800
        }
    );
    assert!(p.filter().starts_with("[0:v]crop=2400:800:300:500,"));
    assert!(p.filter().contains("[s1]scale=750:250:flags=lanczos[o1]"));
}

#[test]
fn a_crop_past_the_edge_is_clamped() {
    let crop = Crop {
        x: 0.9,
        y: -3.0,
        w: 5.0,
        h: f64::NAN,
    };
    let p = image(
        &ImageSpec::avatar(),
        Size::new(1000, 1000),
        crop,
        &Encoding::default(),
    );
    assert!(p.crop.x + p.crop.width <= 1000 && p.crop.y + p.crop.height <= 1000);
    assert_eq!(p.crop.width, p.crop.height);
}

#[test]
fn image_args_strip_metadata_from_every_rendition() {
    let p = image(
        &ImageSpec::banner(),
        Size::new(1500, 500),
        Crop::FULL,
        &Encoding::default(),
    );
    let args: Vec<String> = p
        .args(Path::new("in.jpg"), Path::new("out"))
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(args.iter().filter(|a| *a == "-map_metadata").count(), 2);
    assert_eq!(args.iter().filter(|a| *a == "libwebp").count(), 2);
    assert!(args.contains(&"out/1500x500.webp".into()));
    assert!(args.contains(&"out/750x250.webp".into()));
}

#[test]
fn minimum_sizes_are_256_square_and_1200_by_400() {
    assert!(ImageSpec::avatar().fits(Size::new(256, 256)));
    assert!(!ImageSpec::avatar().fits(Size::new(255, 4000)));
    assert!(ImageSpec::banner().fits(Size::new(1200, 400)));
    assert!(!ImageSpec::banner().fits(Size::new(1199, 900)));
}

#[test]
fn the_presets_are_the_old_avatar_and_banner_numbers() {
    let avatar = ImageSpec::avatar();
    assert_eq!(
        avatar.renditions,
        [
            ("512".to_owned(), Size::new(512, 512)),
            ("128".to_owned(), Size::new(128, 128))
        ]
    );
    assert_eq!(avatar.minimum, Size::new(256, 256));
    let banner = ImageSpec::banner();
    assert_eq!(
        banner.renditions,
        [
            ("1500x500".to_owned(), Size::new(1500, 500)),
            ("750x250".to_owned(), Size::new(750, 250))
        ]
    );
    assert_eq!(banner.minimum, Size::new(1200, 400));
}

#[test]
fn a_custom_spec_trims_to_its_first_renditions_aspect() {
    // 1280x720 reduces to 16:9.
    let spec = ImageSpec::new(
        [("hd", Size::new(1280, 720)), ("sd", Size::new(640, 360))],
        Size::new(640, 360),
    );
    let p = image(
        &spec,
        Size::new(2000, 2000),
        Crop::FULL,
        &Encoding::default(),
    );
    assert_eq!(
        p.crop,
        Rect {
            x: 0,
            y: 437,
            width: 2000,
            height: 1125
        }
    );
    let outs = p.outputs(Path::new("out"));
    assert_eq!(
        outs[0],
        ("hd".to_owned(), Path::new("out/hd.webp").to_path_buf())
    );
    assert!(p.filter().contains("split=2[s0][s1]"));
}

#[test]
fn a_spec_without_renditions_keeps_the_chosen_crop() {
    let spec = ImageSpec::new(Vec::<(String, Size)>::new(), Size::new(1, 1));
    let crop = Crop {
        x: 0.0,
        y: 0.0,
        w: 0.5,
        h: 0.25,
    };
    let p = image(&spec, Size::new(800, 800), crop, &Encoding::default());
    assert_eq!((p.crop.width, p.crop.height), (400, 200));
    assert_eq!(p.renditions.len(), 0);
}

#[test]
fn crop_validity() {
    assert!(Crop::FULL.is_valid());
    for bad in [
        Crop {
            x: -0.1,
            ..Crop::FULL
        },
        Crop {
            w: 0.0,
            ..Crop::FULL
        },
        Crop {
            x: 0.5,
            w: 0.6,
            ..Crop::FULL
        },
        Crop {
            h: f64::NAN,
            ..Crop::FULL
        },
    ] {
        assert!(!bad.is_valid(), "{bad:?}");
    }
}

fn film(cuts: Vec<Cut>) -> mbr_ffmpeg::JoinPlan {
    join(Size::new(768, 512), 24, &Encoding::default(), cuts)
}

#[test]
fn a_join_normalises_every_clip_and_keeps_their_order() {
    let film = join(
        Size::new(769, 512),
        24,
        &Encoding::default(),
        vec![Cut::new(4_000), Cut::new(4_000)],
    );
    assert_eq!(film.size, Size::new(768, 512));
    let graph = film.filter_complex();
    assert!(graph.starts_with("[0:v:0]scale=768:512"), "{graph}");
    assert!(
        graph.ends_with("[c0][c1]concat=n=2:v=1:a=0[film]"),
        "{graph}"
    );
    let args = film.args(&["a.mp4".into(), "-b.mp4".into()], Path::new("film.mp4"));
    let inputs: Vec<_> = args
        .windows(2)
        .filter(|w| w[0] == "-i")
        .map(|w| &w[1])
        .collect();
    assert_eq!(inputs, ["a.mp4", "-b.mp4"]);
    assert_eq!(args.last().unwrap(), "film.mp4");
}

#[test]
fn a_long_film_keeps_time_to_the_frame() {
    // 97 frames at 24 a second is 4041.67 ms; a hundred of them must not drift.
    let starts = film(vec![Cut::new(4_042); 100]).starts_ms();
    assert_eq!(
        (starts.len(), starts[1], starts[100]),
        (101, 4_041, 404_166)
    );
}

#[test]
fn slow_motion_and_holds_lengthen_a_clip_and_entries_do_not() {
    let mut slow = Cut::new(2_000);
    slow.speed = 50;
    slow.hold_ms = 1_000;
    assert_eq!(slow.shown_ms(), 5_000);
    let mut dissolve = Cut::new(2_000);
    dissolve.entry = Entry::Dissolve;
    let mut black = Cut::new(2_000);
    black.entry = Entry::Black;
    let film = film(vec![slow, dissolve, black]);
    assert_eq!(film.starts_ms(), [0, 5_000, 7_000, 9_000]);
    let graph = film.filter_complex();
    for part in [
        "setpts=PTS*100/50,minterpolate",
        // Goes on under the dissolve.
        "trim=end_frame=132[c0]",
        "[c0][c1]xfade=transition=fade:duration=0.500000:offset=5.000000[x1]",
        "trim=end_frame=48,fade=t=out:s=36:n=12[c1]",
        "trim=end_frame=48,fade=t=in:s=0:n=12[c2]",
        "[x1][c2]concat=n=2",
    ] {
        assert!(graph.contains(part), "{part}: {graph}");
    }
}

#[test]
fn titles_are_inputs_after_the_clips() {
    let mut titled = Cut::new(3_000);
    titled.title = Some("t%d.png".into());
    titled.hit_ms = Some(500);
    let film = film(vec![Cut::new(1_000), titled]);
    let graph = film.filter_complex();
    assert!(
        graph.contains("[2:v:0]scale=768:512,format=rgba,fade=t=in:st=0.500"),
        "{graph}"
    );
    assert!(graph.contains("brightness='if(gte(t,0.500)"), "{graph}");
    let args = film.args(&["a.mp4".into(), "b.mp4".into()], Path::new("film.mp4"));
    let at = args.iter().position(|a| a == "t%d.png").unwrap();
    // A percent sign is part of the name, never a numbered sequence.
    assert!(
        args[..at]
            .windows(2)
            .any(|w| w[0] == "-pattern_type" && w[1] == "none")
    );
}

#[test]
fn a_mix_numbers_its_inputs_and_only_ducks_when_someone_speaks() {
    let line = |path: &str, at_ms| mbr_ffmpeg::Line {
        path: path.into(),
        at_ms,
    };
    let mut sound = mbr_ffmpeg::Soundtrack {
        music: Some("tune.mp3".into()),
        lines: vec![line("one.wav", 0), line("two.wav", 5_300)],
        ..Default::default()
    };
    let plan = mix(20_000);
    assert_eq!((plan.fade_in_ms, plan.fade_out_ms), (1_000, 2_500));
    let graph = plan.filter_complex(&sound);
    for part in [
        "[1:a:0]",
        "afade=t=out:st=17.500:d=2.500",
        "[2:a:0]",
        "[3:a:0]",
        "adelay=delays=5300:all=1,asetpts=N/SR/TB[l1]",
        "sidechaincompress",
    ] {
        assert!(graph.contains(part), "{part}: {graph}");
    }
    let args = plan.args(Path::new("in.mp4"), &sound, Path::new("out.mp4"));
    // Every recording is opened with the playlist formats shut out.
    assert_eq!(args.iter().filter(|a| *a == "-format_whitelist").count(), 3);
    assert_eq!(args.iter().filter(|a| *a == "-stream_loop").count(), 1);

    sound.lines.clear();
    assert!(!plan.filter_complex(&sound).contains("sidechaincompress"));
    sound.music = None;
    assert!(sound.is_empty());
    sound.lines.push(line("one.wav", 0));
    assert!(plan.filter_complex(&sound).starts_with("[1:a:0]"));
    sound.lines.clear();
    sound.hits = vec![250, 9_000];
    assert!(!sound.is_empty());
    let graph = plan.filter_complex(&sound);
    assert!(graph.contains("adelay=delays=9000:all=1"), "{graph}");
    assert!(graph.contains("[h0][h1]amix=inputs=2"), "{graph}");
    assert_eq!(mix(2_000).fade_out_ms, 500);
}

#[test]
fn a_camera_moves_over_the_whole_clip_and_a_whip_keeps_time() {
    let mut push = Cut::new(2_000);
    push.camera = Camera::PushIn;
    push.hold_ms = 1_000;
    let mut whip = Cut::new(2_000);
    whip.entry = Entry::Whip;
    let film = film(vec![push, whip]);
    assert_eq!(film.starts_ms(), [0, 3_000, 5_000]);
    let graph = film.filter_complex();
    for part in [
        // The hold, and the frames under the whip.
        "perspective=eval=frame",
        "x0='W*0.08*min(on/79,1)'",
        "trim=end_frame=79[c0]",
        "[c0][c1]xfade=transition=slideleft:duration=0.291666:offset=3.000000,\
         gblur=sigma=32:sigmaV=0.1:enable='between(t,3.000000,3.291666)'[x1]",
        "[x1]concat=n=1",
    ] {
        assert!(graph.contains(part), "{part}: {graph}");
    }
    assert_eq!(graph.matches("perspective").count(), 1);
}

#[test]
fn ambience_goes_under_the_lines_and_effects_over_them() {
    let rain = Ambience {
        bed: Bed::Rain,
        from_ms: 1_000,
        to_ms: 9_000,
    };
    let mut sound = mbr_ffmpeg::Soundtrack {
        ambience: vec![rain],
        ..Default::default()
    };
    assert!(!sound.is_empty());
    let plan = mix(10_000);
    let graph = plan.filter_complex(&sound);
    assert!(graph.contains("atrim=0:8.000"), "{graph}");
    assert!(graph.contains("adelay=delays=1000:all=1"), "{graph}");
    assert!(graph.contains("[a0]amix=inputs=1"), "{graph}");
    sound.music = Some("tune.mp3".into());
    sound.effects = vec![Cue {
        effect: Effect::Click,
        at_ms: 500,
    }];
    sound.lines = vec![mbr_ffmpeg::Line {
        path: "one.wav".into(),
        at_ms: 0,
    }];
    let graph = plan.filter_complex(&sound);
    for part in [
        "[music][a0]amix=inputs=2",
        "[back][key]sidechaincompress",
        "[under][say][e0]amix=inputs=3",
    ] {
        assert!(graph.contains(part), "{part}: {graph}");
    }
}
