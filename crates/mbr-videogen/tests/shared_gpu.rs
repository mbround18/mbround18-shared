//! 023 T037 / SC-005: the image and video generators on one 24 GB GPU under one exclusive
//! `GpuLock`. Its own test binary, so no other generator holds memory. `#[ignore]`: needs a
//! GPU, `MBR_IMAGEGEN_MODEL_DIR` and `MBR_VIDEOGEN_MODEL_DIR`; run with `make test-gpu`.
#![cfg(all(feature = "local", feature = "testkit"))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use mbr_imagegen::local::parts::{GpuLock, Residency};
use mbr_imagegen::{GenerateRequest, ImageGenerator, LocalGenerator};
use mbr_videogen::{CancellationToken, LocalVideoGenerator, VideoGenerator, VideoRequest};

/// Peak used GPU memory (MiB, whole device) while it runs, sampled with `nvidia-smi`.
fn sample_peak(stop: Arc<AtomicBool>, peak: Arc<AtomicU64>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        while !stop.load(Ordering::Relaxed) {
            if let Ok(out) = std::process::Command::new("nvidia-smi")
                .args([
                    "--query-gpu=memory.used",
                    "--format=csv,noheader,nounits",
                    "-i",
                    "0",
                ])
                .output()
                && let Ok(mib) = String::from_utf8_lossy(&out.stdout).trim().parse::<u64>()
            {
                peak.fetch_max(mib, Ordering::Relaxed);
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a GPU, MBR_IMAGEGEN_MODEL_DIR and MBR_VIDEOGEN_MODEL_DIR"]
async fn image_and_video_take_turns_without_running_out_of_memory() {
    let (Some(image_dir), Some(video_dir)) = (
        std::env::var_os("MBR_IMAGEGEN_MODEL_DIR"),
        std::env::var_os("MBR_VIDEOGEN_MODEL_DIR"),
    ) else {
        eprintln!("MBR_IMAGEGEN_MODEL_DIR and MBR_VIDEOGEN_MODEL_DIR are needed: skipping");
        return;
    };
    let lock = GpuLock::new(Residency::Exclusive).with_wait(Duration::from_secs(120));
    let (stop, peak) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicU64::new(0)),
    );
    let sampler = sample_peak(Arc::clone(&stop), Arc::clone(&peak));

    let image = LocalGenerator::builder(image_dir)
        .gpu_lock(lock.clone())
        .build(CancellationToken::new())
        .await
        .expect("image generator loads");
    // Loading the video models releases the image ones (Exclusive).
    let video = LocalVideoGenerator::builder(video_dir)
        .gpu_lock(lock.clone())
        .build(CancellationToken::new())
        .await
        .expect("video generator loads");

    let images = tokio::spawn(async move {
        let mut out = Vec::new();
        for i in 0..10_u64 {
            let started = Instant::now();
            let r = image
                .generate(
                    GenerateRequest::new("a lighthouse on a cliff at dusk", 1024, 1024, 32 << 20)
                        .with_seed(i),
                    CancellationToken::new(),
                )
                .await
                .map(|_| ())
                .map_err(|e| e.code());
            out.push((r, started.elapsed().as_secs_f64()));
        }
        out
    });
    let videos = tokio::spawn(async move {
        let mut out = Vec::new();
        for i in 0..10_u64 {
            let started = Instant::now();
            let r = video
                .generate(
                    VideoRequest::new("waves rolling onto a beach", 768, 512, 49, 64 << 20)
                        .with_seed(i),
                    CancellationToken::new(),
                )
                .await
                .map(|_| ())
                .map_err(|e| e.code());
            out.push((r, started.elapsed().as_secs_f64()));
        }
        out
    });
    let (images, videos) = (images.await.unwrap(), videos.await.unwrap());
    stop.store(true, Ordering::Relaxed);
    sampler.join().unwrap();
    let peak = peak.load(Ordering::Relaxed);

    let report = |name: &str, runs: &[(Result<(), &'static str>, f64)]| {
        for (r, s) in runs {
            eprintln!("LEDGER switch_to_{name}_s={s:.2} result={r:?}");
        }
    };
    report("image", &images);
    report("video", &videos);
    eprintln!("LEDGER shared_peak_mib={peak}");
    for (r, _) in images.iter().chain(&videos) {
        assert!(
            matches!(r, Ok(()) | Err("other")),
            "SC-005: every request completes or is Busy, got {r:?}"
        );
        assert_ne!(*r, Err("out_of_memory"));
    }
    assert!(peak == 0 || peak < 23 * 1024, "peak {peak} MiB");
}

/// Mean absolute difference between two RGB8 frames.
fn frame_diff(a: &[u8], b: &[u8]) -> f64 {
    let sum: u64 = a
        .iter()
        .zip(b)
        .map(|(&x, &y)| u64::from(x.abs_diff(y)))
        .sum();
    #[allow(clippy::cast_precision_loss)]
    let mean = sum as f64 / a.len().max(1) as f64;
    mean
}

/// 024 T015 / SC-002, SC-003: the tavern scene, a picture first then a 10 s loop, on one GPU.
/// Writes `target/videogen-gpu/scene-tavern.mp4` and the picture it started from.
#[cfg(feature = "compose")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a GPU, MBR_IMAGEGEN_MODEL_DIR and MBR_VIDEOGEN_MODEL_DIR"]
async fn tavern_scene_loops_for_ten_seconds() {
    use mbr_videogen::Scene;

    const PICTURE: &str = "A tiefling woman with dark curling ram horns, soft lavender skin and \
        glowing golden eyes, wearing a deep green travelling cloak, sits at a worn oak table in a \
        bustling high-fantasy tavern, holding a steaming porcelain teacup in both hands. Behind \
        her the tavern is crowded and lively: dwarves and elves laughing and raising tankards, a \
        bard playing a lute by a roaring stone hearth, a barmaid carrying plates, lanterns and \
        candles casting warm amber light, wooden beams, smoke and dust in the air. Cinematic, \
        richly detailed, painterly realism.";
    const MOTION: &str = "A tiefling woman with curling horns and lavender skin sits at a tavern \
        table, slowly lifts a steaming teacup to her lips, sips, lowers it and smiles softly. \
        Behind her the crowded tavern bustles: patrons laugh and clink tankards, a barmaid walks \
        past with plates, the bard strums a lute, candle flames flicker and steam curls from the \
        cup. Static camera, warm cinematic lighting.";

    let (Some(image_dir), Some(video_dir)) = (
        std::env::var_os("MBR_IMAGEGEN_MODEL_DIR"),
        std::env::var_os("MBR_VIDEOGEN_MODEL_DIR"),
    ) else {
        eprintln!("MBR_IMAGEGEN_MODEL_DIR and MBR_VIDEOGEN_MODEL_DIR are needed: skipping");
        return;
    };
    let lock = GpuLock::new(Residency::Exclusive).with_wait(Duration::from_secs(300));
    let images = LocalGenerator::builder(image_dir)
        .gpu_lock(lock.clone())
        .build(CancellationToken::new())
        .await
        .expect("image generator loads");
    let videos = LocalVideoGenerator::builder(video_dir)
        .gpu_lock(lock)
        .long_clips()
        .build(CancellationToken::new())
        .await
        .expect("video generator loads");

    let started = Instant::now();
    let out = Scene::new(MOTION)
        .picture_prompt(PICTURE)
        .duration(Duration::from_secs(10))
        .looping()
        .candidates(3)
        .seed(17)
        .raw_frames()
        .on_progress(move |p| {
            eprintln!(
                "LEDGER scene_progress={p:?} at_s={:.1}",
                started.elapsed().as_secs_f64()
            );
        })
        .render(&images, &videos, CancellationToken::new())
        .await
        .expect("the scene renders");
    let took = started.elapsed().as_secs_f64();
    drop((images, videos));

    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/videogen-gpu");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("scene-tavern.mp4"), &out.clip.bytes).unwrap();
    if let Some(picture) = &out.picture {
        std::fs::write(dir.join("scene-tavern-picture.png"), picture).unwrap();
    }

    let frames = out.clip.raw_frames.as_ref().expect("raw frames");
    let in_order: Vec<f64> = frames
        .windows(2)
        .map(|w| frame_diff(&w[0], &w[1]))
        .collect();
    let seam = frame_diff(frames.last().unwrap(), &frames[0]);
    let fade = 24.min(in_order.len());
    #[allow(clippy::cast_precision_loss)]
    let fade_mean = in_order[..fade].iter().sum::<f64>() / fade.max(1) as f64;
    let mut steps = in_order;
    steps.sort_by(f64::total_cmp);
    let median = steps[steps.len() / 2];
    let p90 = steps[steps.len() * 9 / 10];
    let below = steps.iter().filter(|&&s| s < seam).count();
    eprintln!(
        "LEDGER scene_s={took:.1} frames={} duration_s={:.3} seam={seam:.2} median_step={median:.2} p90_step={p90:.2} max_step={:.2} seam_rank={below}/{} fade_mean_step={fade_mean:.2}",
        out.clip.frames,
        out.clip.duration().as_secs_f64(),
        steps.last().copied().unwrap_or_default(),
        steps.len()
    );
    assert!(
        out.clip.duration() >= Duration::from_secs(10),
        "at least 10 s"
    );
    assert!(took < 120.0, "SC-002: {took:.1} s");
    assert!(
        seam <= p90,
        "SC-003: seam {seam:.2} vs 90th-percentile step {p90:.2} (median {median:.2})"
    );
}

/// 026: a request at 768 × 512 for 121 frames (5 s), as the spec's success criteria measure.
fn five_seconds(seed: u64) -> VideoRequest {
    VideoRequest::new(
        "a hand deals playing cards onto a wooden table, close-up, warm light",
        768,
        512,
        121,
        64 << 20,
    )
    .with_seed(seed)
}

/// Seconds to render `req` with the models already loaded.
async fn timed(
    video: &LocalVideoGenerator,
    req: VideoRequest,
) -> (mbr_videogen::GeneratedClip, f64) {
    let started = Instant::now();
    let clip = video
        .generate(req, CancellationToken::new())
        .await
        .expect("clip renders");
    (clip, started.elapsed().as_secs_f64())
}

/// 026 US1 / SC-001, SC-007: the final tier renders a 5 s clip in time on the 13B, and a
/// preview of the same request takes at most half as long.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a GPU and MBR_VIDEOGEN_MODEL_DIR with the 2B and 13B files"]
async fn final_tier_renders_in_time() {
    use mbr_videogen::VideoTier;
    use mbr_videogen::local::MODEL_13B;
    let Some(video_dir) = std::env::var_os("MBR_VIDEOGEN_MODEL_DIR") else {
        eprintln!("MBR_VIDEOGEN_MODEL_DIR is needed: skipping");
        return;
    };
    let video = LocalVideoGenerator::builder(video_dir)
        .tier(VideoTier::Final)
        .max_frames(121)
        .build(CancellationToken::new())
        .await
        .expect("the 13B loads");
    assert_eq!(video.describe().model, MODEL_13B);
    assert_eq!(video.describe().tier, Some(VideoTier::Final));
    // Warm-up: kernels and allocator, as the spike measured with the models loaded.
    let _ = timed(&video, VideoRequest::new("warm-up", 768, 512, 9, 64 << 20)).await;
    let (clip, final_s) = timed(&video, five_seconds(101)).await;
    assert_eq!((clip.frames, clip.model.as_str()), (121, MODEL_13B));
    assert_eq!(clip.tier, Some(VideoTier::Final));
    let (preview, preview_s) = timed(&video, five_seconds(101).with_tier(VideoTier::Preview)).await;
    assert_eq!(preview.tier, Some(VideoTier::Preview));
    eprintln!("LEDGER final_s={final_s:.1} preview_s={preview_s:.1}");
    assert!(final_s < 90.0, "SC-001: final took {final_s:.1} s");
    assert!(
        preview_s <= final_s / 2.0,
        "SC-007: preview took {preview_s:.1} s against the final's {final_s:.1} s"
    );
}

/// 026 US2 / SC-003: draft, a still, preview, final and a draft override on a final-tier
/// generator, all on one exclusive lock with the image generator: every job succeeds and
/// reports the tier and model that made it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a GPU, MBR_IMAGEGEN_MODEL_DIR and MBR_VIDEOGEN_MODEL_DIR with both LTX files"]
async fn tiers_share_one_card() {
    use mbr_videogen::VideoTier;
    use mbr_videogen::local::{MODEL_2B, MODEL_13B};
    let (Some(image_dir), Some(video_dir)) = (
        std::env::var_os("MBR_IMAGEGEN_MODEL_DIR"),
        std::env::var_os("MBR_VIDEOGEN_MODEL_DIR"),
    ) else {
        eprintln!("MBR_IMAGEGEN_MODEL_DIR and MBR_VIDEOGEN_MODEL_DIR are needed: skipping");
        return;
    };
    let lock = GpuLock::new(Residency::Exclusive).with_wait(Duration::from_secs(300));
    let (stop, peak) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicU64::new(0)),
    );
    let sampler = sample_peak(Arc::clone(&stop), Arc::clone(&peak));
    let image = LocalGenerator::builder(image_dir)
        .gpu_lock(lock.clone())
        .build(CancellationToken::new())
        .await
        .expect("image generator loads");
    let video = LocalVideoGenerator::builder(video_dir)
        .tier(VideoTier::Final)
        .max_frames(121)
        .gpu_lock(lock.clone())
        .build(CancellationToken::new())
        .await
        .expect("video generator loads");

    let mut log = Vec::new();
    let (draft, s) = timed(&video, five_seconds(1).with_tier(VideoTier::Draft)).await;
    assert_eq!(
        (draft.tier, draft.model.as_str()),
        (Some(VideoTier::Draft), MODEL_2B)
    );
    log.push(("draft", s));
    let started = Instant::now();
    image
        .generate(
            GenerateRequest::new("a card table in a tavern, warm light", 1152, 768, 32 << 20)
                .with_seed(1),
            CancellationToken::new(),
        )
        .await
        .expect("still renders");
    log.push(("still", started.elapsed().as_secs_f64()));
    for (tier, model, name) in [
        (Some(VideoTier::Preview), MODEL_13B, "preview"),
        (None, MODEL_13B, "final"),
        (Some(VideoTier::Draft), MODEL_2B, "draft override"),
    ] {
        let req = tier.map_or_else(|| five_seconds(1), |t| five_seconds(1).with_tier(t));
        let (clip, s) = timed(&video, req).await;
        assert_eq!(clip.tier, Some(tier.unwrap_or(VideoTier::Final)), "{name}");
        assert_eq!(clip.model, model, "{name}");
        assert_eq!(clip.frames, 121, "{name}");
        log.push((name, s));
    }
    stop.store(true, Ordering::Relaxed);
    sampler.join().unwrap();
    for (name, s) in &log {
        eprintln!("LEDGER shared {name}_s={s:.1}");
    }
    eprintln!(
        "LEDGER shared peak_vram_mib={}",
        peak.load(Ordering::Relaxed)
    );
    drop((image, video));
}
