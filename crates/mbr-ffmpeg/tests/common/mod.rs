#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_lossless
)]
//! Shared helpers for the real-ffmpeg tests (`--features integration`).
//!
//! Inputs are generated with `lavfi`, never real recordings. The tests run one
//! at a time and ffmpeg gets `-threads 4`, so a busy machine stays usable.
//! Without ffmpeg and ffprobe on `PATH`, [`serial`] returns `None` and each
//! test returns early with a message.

#![allow(dead_code, unreachable_pub)]

use std::{
    path::{Path, PathBuf},
    process::Command,
};

use mbr_ffmpeg::{Encoding, Failure, Ffmpeg, Ladder, Limits, Measured, Media, Poster, plan, probe};

/// Serialises the tests in one binary: one ffmpeg run at a time.
pub static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Whether both binaries answer `-version`.
pub fn tools_present() -> bool {
    ["ffmpeg", "ffprobe"].iter().all(|tool| {
        Command::new(tool)
            .arg("-version")
            .output()
            .is_ok_and(|o| o.status.success())
    })
}

/// The one-at-a-time lock, or `None` (after saying so) when ffmpeg or
/// ffprobe is not on `PATH`.
pub async fn serial() -> Option<tokio::sync::MutexGuard<'static, ()>> {
    if !tools_present() {
        eprintln!("skipping: ffmpeg/ffprobe not on PATH");
        return None;
    }
    Some(SERIAL.lock().await)
}

pub const THREADS: &str = "4";

/// `veryfast` keeps CABAC and 8x8 transforms, so outputs are really H.264
/// High, at a fraction of `faster`'s CPU.
pub fn encoding() -> Encoding {
    Encoding {
        preset: "veryfast".into(),
        threads: Some(4),
    }
}

/// A scratch directory, removed when dropped.
pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("mbr-ffmpeg-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    pub fn out(&self) -> PathBuf {
        let out = self.0.join("out");
        std::fs::create_dir_all(&out).unwrap();
        out
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Run ffmpeg from `PATH` to make an input; panics with stderr on failure.
pub fn generate(args: &[&str]) {
    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-nostdin", "-loglevel", "error", "-y"])
        .args(args)
        .output()
        .expect("ffmpeg on PATH");
    assert!(
        out.status.success(),
        "generating input failed: ffmpeg {}\n{}",
        args.join(" "),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// `size` of `testsrc2` for `secs`, H.264 `ultrafast`, optionally with a tone.
pub fn video(path: &Path, size: &str, rate: u32, secs: &str, audio: bool, extra: &[&str]) {
    let src = format!("testsrc2=size={size}:rate={rate}");
    let mut args = vec!["-f", "lavfi", "-i", &src];
    if audio {
        args.extend(["-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000"]);
    }
    args.extend([
        "-t",
        secs,
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
    ]);
    args.extend(["-threads", THREADS]);
    if audio {
        args.extend(["-c:a", "aac", "-shortest"]);
    }
    args.extend(extra);
    let p = path.to_str().unwrap();
    args.push(p);
    generate(&args);
}

/// Copy `from` to `to` with a 90° display matrix: `-display_rotation` on
/// ffmpeg 6+, the legacy `rotate` tag on 5.1 (the bookworm image).
pub fn rotate_90(from: &Path, to: &Path) {
    let (f, t) = (from.to_str().unwrap(), to.to_str().unwrap());
    let modern = Command::new("ffmpeg")
        .args(["-hide_banner", "-nostdin", "-loglevel", "error", "-y"])
        .args(["-display_rotation", "90", "-i", f, "-c", "copy", t])
        .output()
        .unwrap();
    if !modern.status.success() {
        generate(&["-i", f, "-c", "copy", "-metadata:s:v:0", "rotate=90", t]);
    }
}

/// The whole flow for a clip: probe, classify, ladder, verify, poster.
pub struct Processed {
    pub media: Media,
    pub ladder: Ladder,
    pub poster: Poster,
    pub measured: Vec<Measured>,
}

pub async fn process(input: &Path, out: &Path) -> Result<Processed, Failure> {
    let ff = Ffmpeg::default();
    let limits = Limits::default();
    let media = probe::classify(ff.probe(input).await?, &limits)?;
    let plan = plan::ladder(&media, &limits, &encoding());
    let ladder = ff.transcode(&plan, input, out).await?;
    let paths: Vec<PathBuf> = ladder.outputs.iter().map(|(_, p)| p.clone()).collect();
    let measured = ff.verify_outputs(&media, &paths).await?;
    let poster = ff
        .poster(&plan::poster(&media, &limits, &encoding()), input, out)
        .await?;
    Ok(Processed {
        media,
        ladder,
        poster,
        measured,
    })
}

/// Everything ffprobe can say about a file, as JSON.
pub fn ffprobe_all(path: &Path) -> serde_json::Value {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

pub fn video_stream(info: &serde_json::Value) -> &serde_json::Value {
    info["streams"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["codec_type"] == "video")
        .expect("a video stream")
}

pub fn has_audio(info: &serde_json::Value) -> bool {
    info["streams"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s["codec_type"] == "audio")
}

/// No tag anywhere says where, or on what, it was recorded; and no display
/// matrix is left for a player to rotate by again.
pub fn assert_clean(path: &Path) {
    let info = ffprobe_all(path);
    let streams = info["streams"].as_array().unwrap();
    let tags: String = std::iter::once(&info["format"]["tags"])
        .chain(streams.iter().map(|s| &s["tags"]))
        .map(|t| t.to_string().to_lowercase())
        .collect();
    for word in [
        "location",
        "iso6709",
        "make",
        "model",
        "com.apple",
        "+45.5231",
        "iphone",
    ] {
        assert!(
            !tags.contains(word),
            "{} carries {word:?}: {tags}",
            path.display()
        );
    }
    for s in streams {
        assert!(
            s.get("side_data_list").is_none() && s["tags"].get("rotate").is_none(),
            "{} has a display matrix: {s}",
            path.display()
        );
    }
    let bytes = std::fs::read(path).unwrap();
    for needle in [&b"Exif"[..], b"+45.5231", b"iPhone", b"com.apple"] {
        assert!(
            !bytes.windows(needle.len()).any(|w| w == needle),
            "{} contains {:?}",
            path.display(),
            String::from_utf8_lossy(needle)
        );
    }
}

/// Top-level MP4 box types, in file order.
pub fn top_level_boxes(path: &Path) -> Vec<String> {
    let bytes = std::fs::read(path).unwrap();
    let mut at = 0usize;
    let mut boxes = Vec::new();
    while at + 8 <= bytes.len() {
        let mut size = u64::from(u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()));
        let kind = String::from_utf8_lossy(&bytes[at + 4..at + 8]).into_owned();
        if size == 1 {
            size = u64::from_be_bytes(bytes[at + 8..at + 16].try_into().unwrap());
        } else if size == 0 {
            size = (bytes.len() - at) as u64;
        }
        boxes.push(kind);
        at += size as usize;
    }
    boxes
}

pub fn assert_faststart(path: &Path) {
    let boxes = top_level_boxes(path);
    let moov = boxes.iter().position(|b| b == "moov").expect("moov");
    let mdat = boxes.iter().position(|b| b == "mdat").expect("mdat");
    assert!(
        moov < mdat,
        "{}: moov after mdat: {boxes:?}",
        path.display()
    );
}

/// A JPEG as an iPhone writes one: an Exif block naming the phone and where
/// it stood (+45.5231, -122.6765), and an XMP packet from Apple's photo
/// pipeline. The picture is `testsrc2`; only the metadata is iPhone-shaped.
pub fn geotagged_jpeg(path: &Path, size: &str) {
    let plain = path.with_extension("plain.jpg");
    let src = format!("testsrc2=size={size}:rate=1");
    let p = plain.to_str().unwrap();
    generate(&["-f", "lavfi", "-i", &src, "-frames:v", "1", "-q:v", "3", p]);
    let jpeg = std::fs::read(&plain).unwrap();
    assert_eq!(&jpeg[..2], [0xFF, 0xD8], "not a JPEG");

    let mut out = vec![0xFF, 0xD8];
    out.extend(app1(&[b"Exif\0\0".as_slice(), &exif_tiff()].concat()));
    out.extend(app1(
        &[
            b"http://ns.adobe.com/xap/1.0/\0".as_slice(),
            br#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF><rdf:Description photoshop:DateCreated="2026-10-01" apple-fi:Source="com.apple.photos" tiff:Model="iPhone 15 Pro"/></rdf:RDF></x:xmpmeta>"#,
        ]
        .concat(),
    ));
    out.extend(&jpeg[2..]);
    std::fs::write(path, out).unwrap();
    let _ = std::fs::remove_file(plain);
}

fn app1(payload: &[u8]) -> Vec<u8> {
    let len = u16::try_from(payload.len() + 2).unwrap();
    [&[0xFF, 0xE1][..], &len.to_be_bytes(), payload].concat()
}

/// Little-endian TIFF: IFD0 with Make, Model and a GPS IFD pointer; the GPS
/// IFD with latitude and longitude.
fn exif_tiff() -> Vec<u8> {
    fn entry(t: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: u32) {
        t.extend(tag.to_le_bytes());
        t.extend(kind.to_le_bytes());
        t.extend(count.to_le_bytes());
        t.extend(value.to_le_bytes());
    }
    const ASCII: u16 = 2;
    const LONG: u16 = 4;
    const RATIONAL: u16 = 5;
    let make = b"Apple\0";
    let model = b"iPhone 15 Pro\0";
    // Offsets from the start of the TIFF header.
    let ifd0 = 8u32;
    let make_at = ifd0 + 2 + 3 * 12 + 4;
    let model_at = make_at + make.len() as u32;
    let gps_at = model_at + model.len() as u32;
    let lat_at = gps_at + 2 + 4 * 12 + 4;
    let lon_at = lat_at + 24;

    let mut t = b"II*\0".to_vec();
    t.extend(ifd0.to_le_bytes());
    t.extend(3u16.to_le_bytes());
    entry(&mut t, 0x010F, ASCII, make.len() as u32, make_at);
    entry(&mut t, 0x0110, ASCII, model.len() as u32, model_at);
    entry(&mut t, 0x8825, LONG, 1, gps_at);
    t.extend(0u32.to_le_bytes());
    t.extend(make);
    t.extend(model);
    t.extend(4u16.to_le_bytes());
    entry(&mut t, 0x0001, ASCII, 2, u32::from_le_bytes(*b"N\0\0\0"));
    entry(&mut t, 0x0002, RATIONAL, 3, lat_at);
    entry(&mut t, 0x0003, ASCII, 2, u32::from_le_bytes(*b"W\0\0\0"));
    entry(&mut t, 0x0004, RATIONAL, 3, lon_at);
    t.extend(0u32.to_le_bytes());
    for (n, d) in [
        (45, 1),
        (31, 1),
        (2316, 100),
        (122, 1),
        (40, 1),
        (3540, 100),
    ] {
        t.extend((n as u32).to_le_bytes());
        t.extend((d as u32).to_le_bytes());
    }
    t
}

/// None of the bytes of `path` say Exif, GPS, iPhone or Apple.
pub fn assert_no_photo_metadata(path: &Path) {
    let bytes = std::fs::read(path).unwrap();
    for needle in [
        &b"Exif"[..],
        b"EXIF",
        b"XMP ",
        b"GPS",
        b"iPhone",
        b"Apple",
        b"com.apple",
    ] {
        assert!(
            !bytes.windows(needle.len()).any(|w| w == needle),
            "{} contains {:?}",
            path.display(),
            String::from_utf8_lossy(needle)
        );
    }
}
