//! GPU tests for `LocalGenerator` and `Upscaler` (spec 022, US1–US3). All `#[ignore]`: run
//! them with `make test-gpu` on a machine with an NVIDIA GPU and
//! `MBR_IMAGEGEN_MODEL_DIR` pointing at Z-Image-Turbo (the bf16 copy loads fastest). Without
//! that variable every test returns early with a note. Pictures go to
//! `target/imagegen-gpu/` for review; timings and peak memory are printed.
//!
//! Set `MBR_IMAGEGEN_GPU_LONG=1` to include the 8K upscale (about 10 minutes).
#![cfg(all(feature = "local", feature = "upscale", feature = "testkit"))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use mbr_imagegen::{
    CancellationToken, GenerateError, GenerateRequest, ImageGenerator, LocalGenerator,
    RefineStrength, UpscaleRequest, testkit,
};

/// One generator for every test: loading takes ~8 s and 12 GB, and a dropped generator's
/// worker frees its memory asynchronously, so a second one could race it.
fn generator() -> Option<&'static LocalGenerator> {
    static GENERATOR: OnceLock<Option<LocalGenerator>> = OnceLock::new();
    GENERATOR
        .get_or_init(|| {
            let Some(dir) = std::env::var_os("MBR_IMAGEGEN_MODEL_DIR") else {
                eprintln!("MBR_IMAGEGEN_MODEL_DIR is not set: skipping GPU tests");
                return None;
            };
            std::thread::spawn(move || {
                let rt = tokio::runtime::Runtime::new().unwrap();
                let started = Instant::now();
                let generator = rt
                    .block_on(
                        LocalGenerator::builder(dir)
                            .max_size(8192)
                            .build(CancellationToken::new()),
                    )
                    .expect("the generator loads");
                eprintln!("LEDGER cold_build_s={:.2}", started.elapsed().as_secs_f64());
                generator
            })
            .join()
            .ok()
        })
        .as_ref()
}

fn out_dir() -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/imagegen-gpu");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Peak used GPU memory (MiB, whole device) while it runs, sampled with `nvidia-smi`.
struct MemorySampler {
    stop: Arc<AtomicBool>,
    peak: Arc<AtomicU64>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl MemorySampler {
    fn start() -> Self {
        let (stop, peak) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicU64::new(0)),
        );
        let (s, p) = (Arc::clone(&stop), Arc::clone(&peak));
        let handle = std::thread::spawn(move || {
            while !s.load(Ordering::Relaxed) {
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
                    p.fetch_max(mib, Ordering::Relaxed);
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        });
        Self {
            stop,
            peak,
            handle: Some(handle),
        }
    }

    fn finish(mut self) -> u64 {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            h.join().unwrap();
        }
        self.peak.load(Ordering::Relaxed)
    }
}

fn req(w: u32, h: u32, seed: u64) -> GenerateRequest {
    GenerateRequest::new(
        "a crowned stag in a misty forest at dawn, 35mm photo",
        w,
        h,
        64 << 20,
    )
    .with_seed(seed)
}

async fn timed(g: &LocalGenerator, r: GenerateRequest) -> (Vec<u8>, f64) {
    let started = Instant::now();
    let image = g
        .generate(r, CancellationToken::new())
        .await
        .expect("generates");
    (image.bytes.to_vec(), started.elapsed().as_secs_f64())
}

#[tokio::test]
#[ignore = "needs a GPU and MBR_IMAGEGEN_MODEL_DIR"]
async fn conformance() {
    let Some(g) = generator() else { return };
    testkit::run_happy_path(g).await;
    testkit::cancels_promptly(g).await;
    // The cancelled run still holds the worker until its next step.
    tokio::time::sleep(Duration::from_secs(2)).await;
}

#[tokio::test]
#[ignore = "needs a GPU and MBR_IMAGEGEN_MODEL_DIR"]
async fn timings_at_1024_and_peak_memory() {
    let Some(g) = generator() else { return };
    timed(g, req(1024, 1024, 1)).await; // warm-up
    let sampler = MemorySampler::start();
    let (png, s9) = timed(g, req(1024, 1024, 2)).await;
    let peak = sampler.finish();
    std::fs::write(out_dir().join("gen-1024-9.png"), &png).unwrap();
    eprintln!("LEDGER gen_1024_9_s={s9:.2} peak_mib={peak}");
    // SC-001: 9 steps ≤ 13 s; peak < 21 GB with the desktop's share.
    assert!(s9 <= 13.0, "1024 × 9 steps took {s9:.2} s");
    assert!(peak == 0 || peak < 21 * 1024, "peak {peak} MiB");
}

#[tokio::test]
#[ignore = "needs a GPU and MBR_IMAGEGEN_MODEL_DIR"]
async fn same_seed_same_bytes_and_non_square_sizes() {
    let Some(g) = generator() else { return };
    let (a, _) = timed(g, req(768, 768, 42)).await;
    let (b, _) = timed(g, req(768, 768, 42)).await;
    assert_eq!(a, b, "FR-010: a seed reproduces its picture");
    let (tall, s) = timed(g, req(768, 1280, 3)).await;
    std::fs::write(out_dir().join("gen-768x1280.png"), &tall).unwrap();
    eprintln!("LEDGER gen_768x1280_s={s:.2}");
    let (small, s) = timed(g, req(512, 512, 4)).await;
    eprintln!("LEDGER gen_512_s={s:.2} bytes={}", small.len());
}

#[tokio::test]
#[ignore = "needs a GPU and MBR_IMAGEGEN_MODEL_DIR"]
async fn a_second_job_is_busy_and_cancel_frees_the_worker() {
    let Some(g) = generator() else { return };
    let (first, second) = tokio::join!(
        g.generate(req(1024, 1024, 5), CancellationToken::new()),
        async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            g.generate(req(512, 512, 6), CancellationToken::new()).await
        }
    );
    assert!(first.is_ok());
    assert_eq!(second, Err(GenerateError::Busy));

    for round in 0..3 {
        let cancel = CancellationToken::new();
        let trigger = cancel.clone();
        let canceller = async {
            tokio::time::sleep(Duration::from_millis(1500)).await;
            trigger.cancel();
            Instant::now()
        };
        let (result, at) = tokio::join!(g.generate(req(1024, 1024, 7), cancel), canceller);
        assert_eq!(result, Err(GenerateError::Cancelled), "round {round}");
        assert!(
            at.elapsed() < Duration::from_millis(100),
            "round {round}: slow to return"
        );
        // The worker frees itself within a step; then the next job runs.
        let mut freed = false;
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            match g.generate(req(512, 512, 8), CancellationToken::new()).await {
                Err(GenerateError::Busy) => {}
                Ok(_) => {
                    freed = true;
                    break;
                }
                Err(e) => panic!("round {round}: {e}"),
            }
        }
        assert!(freed, "round {round}: the worker stayed busy");
    }
}

#[tokio::test]
#[ignore = "needs a GPU and MBR_IMAGEGEN_MODEL_DIR"]
async fn out_of_memory_is_reported_and_recovered_from() {
    let Some(g) = generator() else { return };
    let result = g
        .generate(req(8192, 8192, 9), CancellationToken::new())
        .await;
    assert_eq!(
        result.as_ref().err(),
        Some(&GenerateError::OutOfMemory),
        "{result:?}"
    );
    timed(g, req(768, 768, 10)).await;
    assert!(g.health().await.is_ok());
}

#[tokio::test]
#[ignore = "needs a GPU and MBR_IMAGEGEN_MODEL_DIR"]
async fn upscale_to_4k() {
    let Some(g) = generator() else { return };
    let (base, _) = timed(g, req(1024, 1024, 11)).await;
    std::fs::write(out_dir().join("up-base-1024.png"), &base).unwrap();
    let sampler = MemorySampler::start();
    let started = Instant::now();
    let up = g
        .upscaler()
        .upscale(
            UpscaleRequest::new(
                base.into(),
                4096,
                4096,
                "a crowned stag in a misty forest at dawn",
            )
            .refine_prompt("fine fur, wet moss, film grain, sharp detail")
            .strength(RefineStrength::Medium)
            .seed(11),
            CancellationToken::new(),
        )
        .await
        .expect("upscales");
    let (s, peak) = (started.elapsed().as_secs_f64(), sampler.finish());
    std::fs::write(out_dir().join("up-4096.png"), &up.bytes).unwrap();
    eprintln!("LEDGER upscale_4096_s={s:.1} peak_mib={peak}");
    assert!(s < 240.0, "SC-005: 4K took {s:.1} s");
}

#[tokio::test]
#[ignore = "needs a GPU and MBR_IMAGEGEN_MODEL_DIR; set MBR_IMAGEGEN_GPU_LONG=1"]
async fn upscale_to_8k() {
    let Some(g) = generator() else { return };
    if std::env::var_os("MBR_IMAGEGEN_GPU_LONG").is_none() {
        eprintln!("MBR_IMAGEGEN_GPU_LONG is not set: skipping the 8K upscale");
        return;
    }
    let (base, _) = timed(g, req(1024, 1024, 12)).await;
    let sampler = MemorySampler::start();
    let started = Instant::now();
    let up = g
        .upscaler()
        .upscale(
            UpscaleRequest::new(
                base.into(),
                8192,
                8192,
                "a crowned stag in a misty forest at dawn",
            )
            .refine_prompt("fine fur, wet moss, film grain, sharp detail")
            .seed(12),
            CancellationToken::new(),
        )
        .await
        .expect("upscales");
    let (s, peak) = (started.elapsed().as_secs_f64(), sampler.finish());
    std::fs::write(out_dir().join("up-8192.png"), &up.bytes).unwrap();
    eprintln!("LEDGER upscale_8192_s={s:.1} peak_mib={peak}");
    assert!(s < 900.0, "SC-005: 8K took {s:.1} s");
    assert!(peak == 0 || peak < 23 * 1024, "peak {peak} MiB");
}
