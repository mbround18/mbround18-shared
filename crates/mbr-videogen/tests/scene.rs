//! Spec 024 US2–US4: `Scene` composes an image generator and a video generator. CPU only,
//! with a recording image fake and `MemVideoGenerator`.
#![cfg(all(feature = "compose", feature = "mem"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::future::Future;
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use mbr_imagegen::{GenerateError, GenerateRequest, GeneratedImage, GeneratorInfo, ImageGenerator};
use mbr_videogen::{
    CancellationToken, MemVideoGenerator, Scene, SceneProgress, VideoError, VideoRequest,
};

const MOTION: &str = "motion-secret: she lifts the teacup";
const PICTURE: &str = "picture-secret: a tiefling in a tavern";

/// An image generator that records each request and returns its seed as the picture bytes.
#[derive(Clone, Default)]
struct Pictures {
    requests: Arc<Mutex<Vec<GenerateRequest>>>,
    delay: Option<Duration>,
    fail: Option<GenerateError>,
}

impl Pictures {
    fn requests(&self) -> Vec<GenerateRequest> {
        self.requests.lock().unwrap().clone()
    }
}

impl ImageGenerator for Pictures {
    fn describe(&self) -> GeneratorInfo {
        GeneratorInfo {
            adapter: "pictures",
            model_label: "fake".into(),
            workflow_fingerprint: None,
        }
    }

    #[allow(clippy::manual_async_fn)] // the trait declares the Send future
    fn health(&self) -> impl Future<Output = mbr_imagegen::Result<()>> + Send {
        async { Ok(()) }
    }

    fn generate(
        &self,
        req: GenerateRequest,
        cancel: CancellationToken,
    ) -> impl Future<Output = mbr_imagegen::Result<GeneratedImage>> + Send {
        let this = self.clone();
        async move {
            this.requests.lock().unwrap().push(req.clone());
            if let Some(delay) = this.delay {
                tokio::select! {
                    () = cancel.cancelled() => return Err(GenerateError::Cancelled),
                    () = tokio::time::sleep(delay) => {}
                }
            }
            if let Some(e) = this.fail {
                return Err(e);
            }
            let seed = req.seed.unwrap_or(0);
            Ok(GeneratedImage {
                bytes: Bytes::from(seed.to_le_bytes().to_vec()),
                content_type: "image/png".into(),
                seed_used: Some(seed),
            })
        }
    }
}

fn only_video(videos: &MemVideoGenerator) -> VideoRequest {
    let mut all = videos.requests();
    assert_eq!(all.len(), 1, "one video request");
    all.remove(0)
}

// ---- US2: picture first, then motion -------------------------------------------------------

#[tokio::test]
async fn the_picture_is_made_larger_then_animated_with_the_motion() {
    let (pictures, videos) = (Pictures::default(), MemVideoGenerator::new());
    let out = Scene::new(MOTION)
        .picture_prompt(PICTURE)
        .negative_prompt("blurry")
        .duration(Duration::from_secs(10))
        .looping()
        .seed(17)
        .render(&pictures, &videos, CancellationToken::new())
        .await
        .unwrap();

    let asked = pictures.requests();
    assert_eq!(asked.len(), 1);
    assert_eq!(
        (asked[0].prompt.as_str(), asked[0].width, asked[0].height),
        (PICTURE, 1152, 768)
    );
    assert_eq!(
        (asked[0].seed, asked[0].negative_prompt.as_str()),
        (Some(17), "blurry")
    );

    let video = only_video(&videos);
    assert_eq!(video.prompt, MOTION);
    assert_eq!(video.negative_prompt, "blurry");
    assert_eq!(video.image.as_deref(), Some(&17u64.to_le_bytes()[..]));
    assert_eq!((video.width, video.height, video.fps), (768, 512, 24));
    assert_eq!(video.duration, Some(Duration::from_secs(10)));
    assert_eq!(video.crossfade, Some(Duration::from_secs(1)));
    assert_eq!(video.seed, Some(17));

    assert_eq!(out.seed, 17);
    assert_eq!(out.chosen, Some(0));
    assert_eq!(out.candidates.len(), 1);
    assert_eq!(out.picture.as_deref(), Some(&17u64.to_le_bytes()[..]));
    assert_eq!(out.clip.frames, 240, "10 s at 24 fps after the loop");
}

#[tokio::test]
async fn raw_frames_are_asked_for_only_when_wanted() {
    let videos = MemVideoGenerator::new();
    let scene = Scene::new(MOTION)
        .duration(Duration::from_secs(1))
        .looping();
    let plain = scene
        .clone()
        .render_video(&videos, CancellationToken::new())
        .await
        .unwrap();
    assert!(plain.clip.raw_frames.is_none());
    let raw = scene
        .raw_frames()
        .render_video(&videos, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(raw.clip.raw_frames.map(|f| f.len()), Some(24));
}

#[tokio::test]
async fn without_a_scene_description_the_clip_comes_from_the_motion_alone() {
    let (pictures, videos) = (Pictures::default(), MemVideoGenerator::new());
    let out = Scene::new(MOTION)
        .render(&pictures, &videos, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(pictures.requests().len(), 0);
    let video = only_video(&videos);
    assert!(video.image.is_none());
    assert_eq!(
        video.duration,
        Some(Duration::from_secs(4)),
        "default length"
    );
    assert_eq!(video.crossfade, None);
    assert_eq!(
        (out.picture, out.chosen, out.candidates.len()),
        (None, None, 0)
    );
}

#[tokio::test]
async fn a_supplied_picture_skips_the_picture_phase() {
    let (pictures, videos) = (Pictures::default(), MemVideoGenerator::new());
    let png = Bytes::from_static(b"my picture");
    let scene = Scene::new(MOTION)
        .picture_prompt(PICTURE)
        .picture(png.clone());
    let out = scene
        .render(&pictures, &videos, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(pictures.requests().len(), 0);
    assert_eq!(only_video(&videos).image, Some(png.clone()));
    assert_eq!(out.picture, Some(png));

    // render_video works for it too, but not for a scene that still needs a picture made.
    let videos = MemVideoGenerator::new();
    assert!(
        scene
            .render_video(&videos, CancellationToken::new())
            .await
            .is_ok()
    );
    let needs_picture = Scene::new(MOTION).picture_prompt(PICTURE);
    assert_eq!(
        needs_picture
            .render_video(&videos, CancellationToken::new())
            .await
            .map(|_| ()),
        Err(VideoError::Invalid("picture generator"))
    );
}

#[tokio::test]
async fn sizes_follow_the_clip_and_can_be_overridden() {
    let cases = [
        ((768, 512), None, (1152, 768)),
        ((512, 768), None, (768, 1152)),
        // 1216 × 704 × 1.5 is over 1280 on the long side: capped, aspect kept.
        ((1216, 704), None, (1280, 736)),
        ((768, 512), Some((1024, 688)), (1024, 688)),
    ];
    for (clip, over, want) in cases {
        let pictures = Pictures::default();
        let mut scene = Scene::new(MOTION)
            .picture_prompt(PICTURE)
            .size(clip.0, clip.1);
        if let Some((w, h)) = over {
            scene = scene.picture_size(w, h);
        }
        scene
            .render(
                &pictures,
                &MemVideoGenerator::new(),
                CancellationToken::new(),
            )
            .await
            .unwrap();
        let r = &pictures.requests()[0];
        assert_eq!((r.width, r.height), want, "clip {clip:?}");
    }
}

#[tokio::test]
async fn a_bad_video_request_is_refused_before_any_picture_is_made() {
    let pictures = Pictures::default();
    let err = Scene::new(MOTION)
        .picture_prompt(PICTURE)
        .duration(Duration::ZERO)
        .render(
            &pictures,
            &MemVideoGenerator::new(),
            CancellationToken::new(),
        )
        .await
        .map(|_| ());
    assert_eq!(err, Err(VideoError::Invalid("duration")));
    assert_eq!(pictures.requests().len(), 0);
}

// ---- US3: candidates and a chooser ---------------------------------------------------------

#[tokio::test]
async fn candidates_use_consecutive_seeds_and_the_chooser_picks_one() {
    let (pictures, videos) = (Pictures::default(), MemVideoGenerator::new());
    let out = Scene::new(MOTION)
        .picture_prompt(PICTURE)
        .candidates(3)
        .seed(40)
        .choose(|c| {
            assert_eq!(c.len(), 3);
            2
        })
        .render(&pictures, &videos, CancellationToken::new())
        .await
        .unwrap();
    let seeds: Vec<_> = pictures.requests().iter().map(|r| r.seed).collect();
    assert_eq!(seeds, vec![Some(40), Some(41), Some(42)]);
    assert_eq!(out.chosen, Some(2));
    assert_eq!(out.candidates.len(), 3);
    assert_eq!(
        only_video(&videos).image.as_deref(),
        Some(&42u64.to_le_bytes()[..])
    );
    assert_eq!(
        only_video(&videos).seed,
        Some(40),
        "the video uses the scene seed"
    );
}

#[tokio::test]
async fn the_default_choice_is_the_first_candidate() {
    let (pictures, videos) = (Pictures::default(), MemVideoGenerator::new());
    let out = Scene::new(MOTION)
        .picture_prompt(PICTURE)
        .candidates(2)
        .seed(5)
        .render(&pictures, &videos, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(out.chosen, Some(0));
    assert_eq!(
        only_video(&videos).image.as_deref(),
        Some(&5u64.to_le_bytes()[..])
    );
}

#[tokio::test]
async fn an_out_of_range_choice_fails_before_animating() {
    let (pictures, videos) = (Pictures::default(), MemVideoGenerator::new());
    let err = Scene::new(MOTION)
        .picture_prompt(PICTURE)
        .candidates(2)
        .choose(|_| 2)
        .render(&pictures, &videos, CancellationToken::new())
        .await
        .map(|_| ());
    assert_eq!(err, Err(VideoError::Invalid("chosen candidate")));
    assert_eq!(videos.calls(), 0);
}

#[tokio::test]
async fn candidate_counts_outside_one_to_eight_are_refused() {
    for n in [0, 9] {
        let pictures = Pictures::default();
        let err = Scene::new(MOTION)
            .picture_prompt(PICTURE)
            .candidates(n)
            .render(
                &pictures,
                &MemVideoGenerator::new(),
                CancellationToken::new(),
            )
            .await
            .map(|_| ());
        assert_eq!(err, Err(VideoError::Invalid("candidates")), "{n}");
        assert_eq!(pictures.requests().len(), 0);
    }
}

// ---- US4: progress, cancellation, errors ---------------------------------------------------

#[tokio::test]
async fn progress_is_reported_in_order() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    Scene::new(MOTION)
        .picture_prompt(PICTURE)
        .candidates(3)
        .choose(|_| 1)
        .on_progress(move |p| log.lock().unwrap().push(p))
        .render(
            &Pictures::default(),
            &MemVideoGenerator::new(),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(
        *seen.lock().unwrap(),
        vec![
            SceneProgress::Picture { index: 1, of: 3 },
            SceneProgress::Picture { index: 2, of: 3 },
            SceneProgress::Picture { index: 3, of: 3 },
            SceneProgress::Chosen { index: 1 },
            SceneProgress::Animating,
            SceneProgress::Done,
        ]
    );

    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    Scene::new(MOTION)
        .on_progress(move |p| log.lock().unwrap().push(p))
        .render(
            &Pictures::default(),
            &MemVideoGenerator::new(),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(
        *seen.lock().unwrap(),
        vec![SceneProgress::Animating, SceneProgress::Done]
    );
}

#[tokio::test(start_paused = true)]
async fn cancelling_while_making_pictures_stops_promptly() {
    let pictures = Pictures {
        delay: Some(Duration::from_secs(10)),
        ..Pictures::default()
    };
    let videos = MemVideoGenerator::new();
    let cancel = CancellationToken::new();
    let trigger = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(1)).await;
        trigger.cancel();
    });
    let started = tokio::time::Instant::now();
    let err = Scene::new(MOTION)
        .picture_prompt(PICTURE)
        .candidates(3)
        .render(&pictures, &videos, cancel)
        .await
        .map(|_| ());
    assert_eq!(err, Err(VideoError::Cancelled));
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(pictures.requests().len(), 1, "no later candidate starts");
    assert_eq!(videos.calls(), 0);
}

#[tokio::test(start_paused = true)]
async fn cancelling_while_animating_stops_promptly() {
    let videos = MemVideoGenerator::new().delay(Duration::from_secs(60));
    let cancel = CancellationToken::new();
    let trigger = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(1)).await;
        trigger.cancel();
    });
    let started = tokio::time::Instant::now();
    let err = Scene::new(MOTION)
        .picture_prompt(PICTURE)
        .render(&Pictures::default(), &videos, cancel)
        .await
        .map(|_| ());
    assert_eq!(err, Err(VideoError::Cancelled));
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[tokio::test]
async fn picture_errors_keep_their_codes() {
    let cases = [
        (GenerateError::OutOfMemory, "out_of_memory"),
        (GenerateError::Refused("policy".into()), "workflow_refused"),
        (GenerateError::Unreachable, "generator_unreachable"),
        (GenerateError::BadOutput("x".into()), "bad_output"),
    ];
    for (fail, code) in cases {
        let pictures = Pictures {
            fail: Some(fail.clone()),
            ..Pictures::default()
        };
        let videos = MemVideoGenerator::new();
        let err = Scene::new(MOTION)
            .picture_prompt(PICTURE)
            .render(&pictures, &videos, CancellationToken::new())
            .await
            .unwrap_err();
        assert_eq!(err.code(), code, "{fail:?}");
        assert_eq!(videos.calls(), 0);
    }
    assert_eq!(
        VideoError::from(GenerateError::Refused("policy".into())),
        VideoError::Refused("policy".into())
    );
}

#[tokio::test]
async fn video_errors_pass_through() {
    let videos = MemVideoGenerator::new().fail_with(|| VideoError::OutOfMemory);
    let err = Scene::new(MOTION)
        .picture_prompt(PICTURE)
        .render(&Pictures::default(), &videos, CancellationToken::new())
        .await
        .unwrap_err();
    assert_eq!(err, VideoError::OutOfMemory);
}

/// Collects everything a `fmt` subscriber writes.
#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test(flavor = "current_thread")]
async fn the_scene_span_carries_counts_and_never_the_descriptions() {
    let captured = Captured::default();
    let sink = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || sink.clone())
        .with_max_level(tracing::Level::TRACE)
        .with_span_events(tracing_subscriber::fmt::format::FmtSpan::CLOSE)
        .with_ansi(false)
        .finish();
    keep_callsites_interested();
    let _guard = tracing::subscriber::set_default(subscriber);
    Scene::new(MOTION)
        .picture_prompt(PICTURE)
        .negative_prompt("negative-secret")
        .candidates(2)
        .seed(9)
        .render(
            &Pictures::default(),
            &MemVideoGenerator::new(),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    let text = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
    assert!(text.contains("videogen.scene"), "{text}");
    for field in ["candidates=2", "chosen=0", "seed=9", "outcome=\"ok\""] {
        assert!(text.contains(field), "missing {field}: {text}");
    }
    assert!(!text.contains("secret"), "a description leaked: {text}");
}

#[test]
fn debug_prints_lengths_not_descriptions() {
    let text = format!(
        "{:?}",
        Scene::new(MOTION)
            .picture_prompt(PICTURE)
            .negative_prompt("negative-secret")
    );
    assert!(!text.contains("secret"), "{text}");
    assert!(text.contains("motion_chars"), "{text}");
}

/// Keeps one always-interested subscriber registered for the whole process.
///
/// `tracing` caches, per callsite, whether any registered subscriber is interested. A callsite
/// first reached on a thread with no subscriber can cache "never" at the moment another thread
/// installs its own, and that thread's capture then misses the event. With this one held, the
/// cache can only say "always", so each thread's own default decides. It is nobody's default,
/// so it records nothing and leaves the global default free.
fn keep_callsites_interested() {
    static KEEP: std::sync::OnceLock<tracing::Dispatch> = std::sync::OnceLock::new();
    KEEP.get_or_init(|| tracing::Dispatch::new(tracing_subscriber::registry()));
}
