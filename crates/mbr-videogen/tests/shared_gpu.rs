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
