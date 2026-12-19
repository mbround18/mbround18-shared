//! GPU tests for `LocalVideoGenerator` (spec 023, US1 and US2). All `#[ignore]`: run them with
//! `make test-gpu` on a machine with an NVIDIA GPU and `MBR_VIDEOGEN_MODEL_DIR` pointing at
//! LTX-Video 0.9.8 2B distilled. Without that variable every test returns early with a note.
//! Clips go to `target/videogen-gpu/` for review; timings and peak memory are printed as
//! `LEDGER` lines.
#![cfg(all(feature = "local", feature = "testkit"))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use mbr_videogen::local::{LocalVideoGenerator, prepare_image};
use mbr_videogen::{CancellationToken, VideoError, VideoGenerator, VideoRequest, testkit};
use tracing::field::{Field, Visit};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::{Context, SubscriberExt};

const FOX: &str = "A red fox trots through fresh snow in a birch forest at golden hour, \
                   its breath steaming, the camera tracking alongside at low height";

/// Watches the generator's events: the last denoising step, the last T5 time, and an
/// optional token to cancel once a given step has finished.
#[derive(Default)]
struct Watch {
    last_step: AtomicU64,
    t5_ms: AtomicU64,
    cancel_after: Mutex<Option<(u64, CancellationToken)>>,
}

fn watch() -> &'static Watch {
    static WATCH: OnceLock<Watch> = OnceLock::new();
    WATCH.get_or_init(Watch::default)
}

struct WatchLayer;

#[derive(Default)]
struct Numbers {
    step: Option<u64>,
    ms: Option<u64>,
    phase: Option<String>,
}

impl Visit for Numbers {
    fn record_u64(&mut self, field: &Field, value: u64) {
        match field.name() {
            "step" => self.step = Some(value),
            "ms" => self.ms = Some(value),
            _ => {}
        }
    }
    fn record_i64(&mut self, field: &Field, value: i64) {
        if let Ok(v) = u64::try_from(value) {
            self.record_u64(field, v);
        }
    }
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "phase" {
            self.phase = Some(value.to_owned());
        }
    }
    fn record_debug(&mut self, _: &Field, _: &dyn std::fmt::Debug) {}
}

impl<S: tracing::Subscriber> Layer<S> for WatchLayer {
    fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
        let mut n = Numbers::default();
        event.record(&mut n);
        let w = watch();
        match event.metadata().name() {
            "videogen.step" => {
                let step = n.step.unwrap_or(0);
                w.last_step.store(step, Ordering::SeqCst);
                if std::env::var_os("MBR_VIDEOGEN_TRACE").is_some() {
                    eprintln!("TRACE step={step} ms={:?}", n.ms);
                }
                let guard = w.cancel_after.lock().unwrap();
                if let Some((after, token)) = guard.as_ref()
                    && step >= *after
                {
                    token.cancel();
                }
            }
            "videogen.local.t5" => w.t5_ms.store(n.ms.unwrap_or(0), Ordering::SeqCst),
            "videogen.local.phase" if std::env::var_os("MBR_VIDEOGEN_TRACE").is_some() => {
                eprintln!(
                    "TRACE {} {:?} step={:?} ms={:?}",
                    event.metadata().name(),
                    n.phase,
                    n.step,
                    n.ms
                );
            }
            _ => {}
        }
    }
}

/// One generator for every test: loading takes ~15 GB, and a dropped generator's worker frees
/// its memory asynchronously, so a second one could race it.
fn generator() -> Option<&'static LocalVideoGenerator> {
    static GENERATOR: OnceLock<Option<LocalVideoGenerator>> = OnceLock::new();
    GENERATOR
        .get_or_init(|| {
            let _ = tracing::subscriber::set_global_default(
                tracing_subscriber::registry()
                    .with(WatchLayer.with_filter(tracing_subscriber::filter::LevelFilter::DEBUG)),
            );
            let Some(dir) = std::env::var_os("MBR_VIDEOGEN_MODEL_DIR") else {
                eprintln!("MBR_VIDEOGEN_MODEL_DIR is not set: skipping GPU tests");
                return None;
            };
            std::thread::spawn(move || {
                let rt = tokio::runtime::Runtime::new().unwrap();
                let started = Instant::now();
                let generator = rt
                    .block_on(
                        LocalVideoGenerator::builder(dir)
                            .max_frames(257)
                            .max_pixels(1216 * 704)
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
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/videogen-gpu");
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

fn t2v(w: u32, h: u32, frames: u32, seed: u64) -> VideoRequest {
    VideoRequest::new(FOX, w, h, frames, 64 << 20).with_seed(seed)
}

async fn timed(g: &LocalVideoGenerator, r: VideoRequest) -> (mbr_videogen::GeneratedClip, f64) {
    let started = Instant::now();
    let clip = g
        .generate(r, CancellationToken::new())
        .await
        .expect("generates");
    (clip, started.elapsed().as_secs_f64())
}

/// The codec ffprobe reports for the clip at `path`, if ffprobe is installed.
fn ffprobe_codec(path: &std::path::Path) -> Option<String> {
    let out = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=codec_name,nb_frames",
            "-of",
            "csv=p=0",
        ])
        .arg(path)
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// After a cancelled run, wait until the worker has let go before the next test.
async fn let_worker_settle() {
    tokio::time::sleep(Duration::from_secs(3)).await;
}

#[tokio::test]
#[ignore = "needs a GPU and MBR_VIDEOGEN_MODEL_DIR"]
async fn conformance() {
    let Some(g) = generator() else { return };
    testkit::run_happy_path(g).await;
    testkit::cancels_promptly(g).await;
    let_worker_settle().await;
}

#[tokio::test]
#[ignore = "needs a GPU and MBR_VIDEOGEN_MODEL_DIR"]
async fn prompt_to_video_768x512x97_timing_and_memory() {
    let Some(g) = generator() else { return };
    // Warm-up: also the T5 encoding, which the timed run then finds in the cache.
    let (_, cold) = timed(g, t2v(768, 512, 97, 1)).await;
    eprintln!(
        "LEDGER t2v_first_s={cold:.2} t5_encode_s={:.2}",
        Duration::from_millis(watch().t5_ms.load(Ordering::SeqCst)).as_secs_f64()
    );
    let sampler = MemorySampler::start();
    let (clip, secs) = timed(g, t2v(768, 512, 97, 2)).await;
    let peak = sampler.finish();
    let path = out_dir().join("t2v-768x512.mp4");
    std::fs::write(&path, &clip.bytes).unwrap();
    eprintln!(
        "LEDGER t2v_768x512x97_s={secs:.2} peak_mib={peak} bytes={}",
        clip.bytes.len()
    );
    assert_eq!((clip.frames, clip.width, clip.height), (97, 768, 512));
    assert_eq!(clip.content_type, "video/mp4");
    if let Some(probe) = ffprobe_codec(&path) {
        eprintln!("LEDGER t2v_ffprobe={probe}");
        assert!(probe.starts_with("h264"), "{probe}");
    }
    // SC-001: < 20 s and < 18 GB including the desktop's share.
    assert!(secs < 20.0, "97 frames took {secs:.2} s");
    assert!(peak == 0 || peak < 18 * 1024, "peak {peak} MiB");
}

#[tokio::test]
#[ignore = "needs a GPU and MBR_VIDEOGEN_MODEL_DIR"]
async fn same_seed_same_bytes() {
    let Some(g) = generator() else { return };
    let (a, _) = timed(g, t2v(512, 512, 49, 42)).await;
    let (b, s) = timed(g, t2v(512, 512, 49, 42)).await;
    eprintln!("LEDGER t2v_512x512x49_s={s:.2}");
    assert_eq!(a.bytes, b.bytes, "FR-010: a seed reproduces its clip");
}

#[tokio::test]
#[ignore = "needs a GPU and MBR_VIDEOGEN_MODEL_DIR"]
async fn cancel_after_step_2_stops_before_step_3() {
    let Some(g) = generator() else { return };
    let cancel = CancellationToken::new();
    *watch().cancel_after.lock().unwrap() = Some((2, cancel.clone()));
    let result = g.generate(t2v(768, 512, 97, 5), cancel).await;
    assert_eq!(result.map(|_| ()), Err(VideoError::Cancelled));
    let_worker_settle().await;
    *watch().cancel_after.lock().unwrap() = None;
    assert_eq!(
        watch().last_step.load(Ordering::SeqCst),
        2,
        "no step after 2"
    );
    timed(g, t2v(512, 512, 9, 6)).await; // the next request succeeds
}

#[tokio::test]
#[ignore = "needs a GPU and MBR_VIDEOGEN_MODEL_DIR"]
async fn too_long_a_clip_is_out_of_memory_and_recovers() {
    let Some(g) = generator() else { return };
    let result = g
        .generate(t2v(1216, 704, 257, 7), CancellationToken::new())
        .await;
    eprintln!(
        "LEDGER t2v_257_frames={:?}",
        result.as_ref().map(|c| c.frames)
    );
    assert_eq!(result.map(|_| ()), Err(VideoError::OutOfMemory), "FR-014");
    timed(g, t2v(512, 512, 9, 8)).await; // usable afterwards
}

/// 022's 1024 reference picture, written by `make test-gpu`'s image tests.
fn reference_picture() -> Option<Vec<u8>> {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/imagegen-gpu/gen-1024-9.png");
    let bytes = std::fs::read(&path).ok();
    if bytes.is_none() {
        eprintln!(
            "no {}: run mbr-imagegen's GPU tests first; skipping",
            path.display()
        );
    }
    bytes
}

#[tokio::test]
#[ignore = "needs a GPU and MBR_VIDEOGEN_MODEL_DIR"]
async fn image_to_video_keeps_the_first_frame() {
    let Some(g) = generator() else { return };
    let Some(png) = reference_picture() else {
        return;
    };
    let req = || {
        VideoRequest::image_to_video(png.clone().into(), FOX, 768, 512, 97, 64 << 20)
            .with_seed(11)
            .with_raw_frames()
    };
    let sampler = MemorySampler::start();
    let (clip, secs) = timed(g, req()).await;
    let peak = sampler.finish();
    std::fs::write(out_dir().join("i2v-768x512.mp4"), &clip.bytes).unwrap();
    assert_eq!(
        (clip.frames, clip.width, clip.height),
        (97, 768, 512),
        "US1-2"
    );
    let expected = prepare_image(&png, 768, 512).unwrap();
    let first = &clip.raw_frames.as_ref().expect("raw frames")[0];
    #[allow(clippy::cast_precision_loss)] // byte counts far below 2^52
    let mae = first
        .iter()
        .zip(&expected)
        .map(|(&a, &b)| f64::from(a.abs_diff(b)))
        .sum::<f64>()
        / expected.len() as f64;
    eprintln!("LEDGER i2v_768x512x97_s={secs:.2} peak_mib={peak} i2v_first_frame_mae={mae:.2}");
    let (again, _) = timed(g, req()).await;
    assert_eq!(
        clip.bytes, again.bytes,
        "US1-3: same input and seed, same clip"
    );
    assert!(secs < 20.0, "image→video took {secs:.2} s");
    assert!(peak == 0 || peak < 18 * 1024, "peak {peak} MiB");
    assert!(mae <= 8.0, "SC-002: first-frame MAE {mae:.2}");
}
