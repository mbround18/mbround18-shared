//! CPU tests for spec 023: the port's request rules and error codes (no features), and the
//! local adapter's pieces that run without a GPU (feature `local`).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use bytes::Bytes;
use mbr_imagegen::GenerateError;
use mbr_videogen::{VideoError, VideoRequest};

const PROMPT: &str = "MARKER-PROMPT-9a1f";
const NEGATIVE: &str = "MARKER-NEGATIVE-3c7e";
const IMAGE: &[u8] = b"MARKER-IMAGE-b52d";

/// Spoils one field of a request.
type Spoil = fn(&mut VideoRequest);

fn request() -> VideoRequest {
    VideoRequest::new(PROMPT, 768, 512, 97, 1 << 20)
}

#[test]
fn validate_names_each_unusable_field() {
    let cases: [(&str, Spoil); 6] = [
        ("width", |r| r.width = 0),
        ("height", |r| r.height = 0),
        ("frames", |r| r.frames = 0),
        ("fps", |r| r.fps = 0),
        ("fps", |r| r.fps = 61),
        ("max_bytes", |r| r.max_bytes = 0),
    ];
    for (field, spoil) in cases {
        let mut req = request();
        spoil(&mut req);
        assert_eq!(req.validate(), Err(VideoError::Invalid(field)), "{field}");
    }
    assert_eq!(request().validate(), Ok(()));
    assert_eq!(request().with_fps(60).validate(), Ok(()));
    assert_eq!(request().with_fps(1).validate(), Ok(()));
}

#[test]
fn builder_defaults() {
    let req = request();
    assert_eq!(req.fps, 24);
    assert_eq!(req.seed, None);
    assert!(req.negative_prompt.is_empty() && req.run_label.is_empty());
    assert!(req.image.is_none() && !req.raw_frames);
    let req = VideoRequest::image_to_video(Bytes::from_static(IMAGE), PROMPT, 512, 512, 9, 1)
        .with_seed(3)
        .with_raw_frames();
    assert_eq!(req.image.as_deref(), Some(IMAGE));
    assert_eq!(
        (req.width, req.height, req.frames, req.fps),
        (512, 512, 9, 24)
    );
    assert_eq!(req.seed, Some(3));
    assert!(req.raw_frames);
}

#[test]
fn debug_shows_no_description_or_picture() {
    let req = VideoRequest::image_to_video(Bytes::from_static(IMAGE), PROMPT, 512, 512, 9, 1)
        .with_negative_prompt(NEGATIVE);
    let text = format!("{req:?}");
    for marker in [PROMPT, NEGATIVE, std::str::from_utf8(IMAGE).unwrap()] {
        assert!(!text.contains(marker), "Debug leaks {marker}: {text}");
    }
    assert!(
        text.contains(&format!("image_bytes: Some({})", IMAGE.len())),
        "{text}"
    );
}

#[test]
fn codes_match_the_image_port() {
    let pairs = [
        (VideoError::Unreachable, GenerateError::Unreachable),
        (VideoError::Busy, GenerateError::Busy),
        (VideoError::OutOfMemory, GenerateError::OutOfMemory),
        (VideoError::Timeout, GenerateError::Timeout),
        (VideoError::Cancelled, GenerateError::Cancelled),
        (
            VideoError::BadOutput(String::new()),
            GenerateError::BadOutput(String::new()),
        ),
        (
            VideoError::Protocol(String::new()),
            GenerateError::Protocol(String::new()),
        ),
        (VideoError::Invalid("size"), GenerateError::Invalid("size")),
        (
            VideoError::InvalidFrames {
                requested: 100,
                below: 97,
                above: 105,
            },
            GenerateError::Invalid("frames"),
        ),
    ];
    for (video, image) in pairs {
        assert_eq!(video.code(), image.code(), "{video:?}");
    }
}

#[test]
fn invalid_frames_names_the_nearest_counts() {
    let e = VideoError::InvalidFrames {
        requested: 100,
        below: 97,
        above: 105,
    };
    assert_eq!(e.to_string(), "frame count 100 is not valid; use 97 or 105");
}

#[cfg(feature = "local")]
mod local {
    use mbr_videogen::VideoError;
    use mbr_videogen::local::{RgbFrame, encode_mp4};

    /// A deterministic moving gradient.
    fn gradient(w: u32, h: u32, n: u32) -> Vec<Vec<u8>> {
        (0..n)
            .map(|t| {
                (0..h)
                    .flat_map(|y| {
                        (0..w).flat_map(move |x| {
                            [(x + 4 * t) % 256, (y + 2 * t) % 256, x.midpoint(y) % 256]
                                .map(|c| u8::try_from(c).unwrap())
                        })
                    })
                    .collect()
            })
            .collect()
    }

    fn frames(data: &[Vec<u8>], w: u32, h: u32) -> Vec<RgbFrame<'_>> {
        data.iter()
            .map(|d| RgbFrame {
                width: w,
                height: h,
                data: d,
            })
            .collect()
    }

    /// Top-level MP4 boxes, in order.
    fn boxes(mp4: &[u8]) -> Vec<String> {
        let mut out = Vec::new();
        let mut i = 0;
        while i + 8 <= mp4.len() {
            let size = u32::from_be_bytes(mp4[i..i + 4].try_into().unwrap()) as usize;
            out.push(String::from_utf8_lossy(&mp4[i + 4..i + 8]).into_owned());
            if size < 8 {
                break;
            }
            i += size;
        }
        out
    }

    #[test]
    fn encodes_a_fast_start_mp4_deterministically() {
        let data = gradient(256, 256, 9);
        let input = frames(&data, 256, 256);
        let a = encode_mp4(&input, 24, 500_000, 1 << 20).unwrap();
        let order = boxes(&a);
        assert_eq!(order.first().map(String::as_str), Some("ftyp"), "{order:?}");
        let moov = order.iter().position(|b| b == "moov").expect("moov");
        let mdat = order.iter().position(|b| b == "mdat").expect("mdat");
        assert!(moov < mdat, "fast start: {order:?}");
        let b = encode_mp4(&input, 24, 500_000, 1 << 20).unwrap();
        assert_eq!(a, b, "same frames, same bytes");
    }

    #[test]
    fn a_cap_below_the_clip_is_bad_output() {
        let data = gradient(64, 64, 9);
        let err = encode_mp4(&frames(&data, 64, 64), 24, 0, 1).unwrap_err();
        assert_eq!(err.code(), "bad_output");
    }

    #[test]
    fn unusable_frames_or_rates_are_invalid() {
        let data = gradient(64, 64, 2);
        let good = frames(&data, 64, 64);
        assert_eq!(
            encode_mp4(&[], 24, 0, 1 << 20),
            Err(VideoError::Invalid("frames"))
        );
        let odd = [RgbFrame {
            width: 63,
            height: 64,
            data: &data[0][..63 * 64 * 3],
        }];
        assert_eq!(
            encode_mp4(&odd, 24, 0, 1 << 20),
            Err(VideoError::Invalid("frames"))
        );
        let mixed = [
            good[0],
            RgbFrame {
                width: 32,
                height: 32,
                data: &data[1][..32 * 32 * 3],
            },
        ];
        assert_eq!(
            encode_mp4(&mixed, 24, 0, 1 << 20),
            Err(VideoError::Invalid("frames"))
        );
        assert_eq!(
            encode_mp4(&good, 0, 0, 1 << 20),
            Err(VideoError::Invalid("fps"))
        );
        assert_eq!(
            encode_mp4(&good, 61, 0, 1 << 20),
            Err(VideoError::Invalid("fps"))
        );
    }

    /// Writes the `mem` adapter's fixture. Run by hand after an encoder change:
    /// `cargo test -p mbr-videogen --features local --test local_cpu -- --ignored write_mem_fixture`
    #[test]
    #[ignore = "writes src/fixtures/mem-9f-64.mp4"]
    fn write_mem_fixture() {
        let data = gradient(64, 64, 9);
        let clip = encode_mp4(&frames(&data, 64, 64), 24, 0, 1 << 20).unwrap();
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/fixtures/mem-9f-64.mp4");
        std::fs::create_dir_all(std::path::Path::new(path).parent().unwrap()).unwrap();
        std::fs::write(path, &clip).unwrap();
    }
}

#[cfg(feature = "local")]
mod input {
    use std::io::Cursor;

    use image::{ImageFormat, RgbImage};
    use mbr_videogen::VideoError;
    use mbr_videogen::local::prepare_image;

    fn picture(w: u32, h: u32, format: ImageFormat) -> Vec<u8> {
        let img = RgbImage::from_fn(w, h, |x, y| {
            image::Rgb([x % 256, y % 256, (x + y) % 256].map(|c| u8::try_from(c).unwrap()))
        });
        let mut out = Cursor::new(Vec::new());
        img.write_to(&mut out, format).unwrap();
        out.into_inner()
    }

    #[test]
    fn a_square_png_is_cropped_to_3_2_then_resized() {
        let png = picture(1024, 1024, ImageFormat::Png);
        let rgb = prepare_image(&png, 768, 512).unwrap();
        assert_eq!(rgb.len(), 768 * 512 * 3);
        // The crop keeps the middle rows: the top-left pixel comes from row ~171.
        let green = rgb[1];
        assert!((160..=185).contains(&green), "top-left green {green}");
        assert_eq!(rgb, prepare_image(&png, 768, 512).unwrap(), "deterministic");
    }

    #[test]
    fn a_portrait_jpeg_at_its_own_size_is_kept() {
        let jpeg = picture(512, 768, ImageFormat::Jpeg);
        let rgb = prepare_image(&jpeg, 512, 768).unwrap();
        assert_eq!(rgb.len(), 512 * 768 * 3);
    }

    #[test]
    fn small_or_broken_inputs_are_refused() {
        let small = picture(200, 600, ImageFormat::Png);
        assert_eq!(
            prepare_image(&small, 512, 512),
            Err(VideoError::Invalid("input picture"))
        );
        let junk = b"MARKER-NOT-A-PICTURE";
        let err = prepare_image(junk, 512, 512).unwrap_err();
        assert_eq!(err, VideoError::BadOutput("input is not a picture".into()));
        assert!(!format!("{err:?}{err}").contains("MARKER"));
    }
}

#[cfg(feature = "local")]
mod gpu_lock {
    use std::time::{Duration, Instant};

    use mbr_imagegen::local::parts::{GpuLock, Residency};
    use mbr_videogen::CancellationToken;
    use mbr_videogen::local::{LoadError, LocalVideoGenerator};

    /// A directory the generator finds complete, whose weights are not safetensors.
    fn junk_model_dir(root: &std::path::Path) -> std::path::PathBuf {
        std::fs::create_dir_all(root.join("text_encoder_gguf")).unwrap();
        std::fs::write(root.join("ltxv-2b-0.9.8-distilled.safetensors"), b"junk").unwrap();
        std::fs::write(
            root.join("text_encoder_gguf/t5-v1_1-xxl-encoder-Q5_K_M.gguf"),
            b"",
        )
        .unwrap();
        std::fs::write(root.join("text_encoder_gguf/tokenizer.json"), b"{}").unwrap();
        root.to_path_buf()
    }

    #[tokio::test]
    async fn a_held_lock_is_busy_quickly_and_a_wait_proceeds_when_freed() {
        let dir = tempfile::tempdir().unwrap();
        let models = junk_model_dir(dir.path());
        let lock = GpuLock::new(Residency::Exclusive);
        let holder = lock.join(|| None);
        let held = holder.acquire().await.unwrap();

        let started = Instant::now();
        let e = LocalVideoGenerator::builder(&models)
            .gpu_lock(lock.clone())
            .build(CancellationToken::new())
            .await
            .unwrap_err();
        assert!(matches!(e, LoadError::Device(_)), "{e:?}");
        assert!(started.elapsed() < Duration::from_millis(100));

        let waiting = lock.with_wait(Duration::from_secs(1));
        let freer = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(500)).await;
            drop(held);
        });
        let e = LocalVideoGenerator::builder(&models)
            .gpu_lock(waiting)
            .build(CancellationToken::new())
            .await
            .unwrap_err();
        freer.await.unwrap();
        assert!(
            matches!(e, LoadError::BadWeights(_)),
            "reached loading: {e:?}"
        );
    }
}
