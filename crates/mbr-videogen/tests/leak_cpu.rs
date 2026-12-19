//! 023 T025 / SC-007, on a machine without a GPU: the local generator's build paths that need
//! no weights, and a leak check. A marker description, negative description and model
//! directory name never appear in a `LoadError`'s or `VideoError`'s `Display` or `Debug`, nor
//! in any span or event. Its own file: it installs a global subscriber.
#![cfg(feature = "local")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Write;
use std::sync::{Arc, Mutex};

use mbr_videogen::local::{LoadError, LocalVideoGenerator};
use mbr_videogen::{CancellationToken, VideoRequest};
use tracing_subscriber::fmt::format::FmtSpan;

const DIR: &str = "MARKER-DIR-61c3";
const PROMPT: &str = "MARKER-PROMPT-0e9b";
const NEGATIVE: &str = "MARKER-NEGATIVE-d4a8";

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

fn assert_clean(what: &str, text: &str) {
    for marker in [DIR, PROMPT, NEGATIVE] {
        assert!(!text.contains(marker), "{what} leaks {marker}: {text}");
    }
}

/// A model directory with every part present but a weights file that is not safetensors.
fn broken_model_dir(root: &std::path::Path) -> std::path::PathBuf {
    let dir = root.join(DIR);
    std::fs::create_dir_all(dir.join("text_encoder_gguf")).unwrap();
    std::fs::write(
        dir.join("ltxv-2b-0.9.8-distilled.safetensors"),
        b"\xff\xff\xff\xff\xff\xff\xff\x7fjunk",
    )
    .unwrap();
    std::fs::write(
        dir.join("text_encoder_gguf/t5-v1_1-xxl-encoder-Q5_K_M.gguf"),
        b"",
    )
    .unwrap();
    std::fs::write(dir.join("text_encoder_gguf/tokenizer.json"), b"{}").unwrap();
    dir
}

#[tokio::test]
async fn build_failures_touch_no_device_and_leak_nothing() {
    let captured = Captured::default();
    let writer = captured.clone();
    // Global: the load runs on the generator's own thread.
    tracing::subscriber::set_global_default(
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_span_events(FmtSpan::FULL)
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish(),
    )
    .unwrap();

    let root = tempfile::tempdir().unwrap();
    let mut seen = Vec::new();

    // Missing parts: found before any device work.
    let missing = root.path().join(DIR).join("absent");
    let e = LocalVideoGenerator::builder(&missing)
        .build(CancellationToken::new())
        .await
        .unwrap_err();
    assert_eq!(e, LoadError::MissingFile("transformer weights"));
    seen.push(format!("{e} {e:?}"));

    // Cancelled before loading.
    let cancel = CancellationToken::new();
    cancel.cancel();
    let e = LocalVideoGenerator::builder(&missing)
        .build(cancel)
        .await
        .unwrap_err();
    assert_eq!(e, LoadError::Cancelled);
    seen.push(format!("{e} {e:?}"));

    // An unusable setting.
    let e = LocalVideoGenerator::builder(&missing)
        .max_frames(100)
        .build(CancellationToken::new())
        .await
        .unwrap_err();
    assert_eq!(e, LoadError::Invalid("max_frames"));
    seen.push(format!("{e} {e:?}"));

    // Unreadable weights: reaches the worker's load, which fails before using them.
    let dir = broken_model_dir(root.path());
    let e = LocalVideoGenerator::builder(&dir)
        .build(CancellationToken::new())
        .await
        .unwrap_err();
    assert!(matches!(e, LoadError::BadWeights(_)), "{e:?}");
    seen.push(format!("{e} {e:?}"));

    // Requests' Debug output.
    let req = VideoRequest::new(PROMPT, 768, 512, 97, 1 << 20).with_negative_prompt(NEGATIVE);
    seen.push(format!("{req:?}"));

    for text in &seen {
        assert_clean("an error or request", text);
    }
    let log = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
    assert!(
        log.contains("videogen.local.load"),
        "the load span was recorded: {log}"
    );
    assert_clean("telemetry", &log);
}
