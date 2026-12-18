//! 022 SC-008, on a machine without a GPU: a marker description, refine description and
//! model directory name never appear in a `LoadError` or `GenerateError`'s `Display` or
//! `Debug`, nor in any span or event, on the error paths reachable without model weights.
#![cfg(all(feature = "local", feature = "upscale"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Write;
use std::sync::{Arc, Mutex};

use mbr_imagegen::{CancellationToken, LoadError, LocalGenerator, UpscaleRequest};
use tracing_subscriber::fmt::format::FmtSpan;

const DIR: &str = "MARKER-DIR-5d0e";
const PROMPT: &str = "MARKER-PROMPT-c41b";
const REFINE: &str = "MARKER-REFINE-77aa";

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
    for marker in [DIR, PROMPT, REFINE] {
        assert!(!text.contains(marker), "{what} leaks {marker}: {text}");
    }
}

/// A model directory with every part present but a transformer shard that is not safetensors.
fn broken_model_dir(root: &std::path::Path) -> std::path::PathBuf {
    let dir = root.join(DIR);
    for sub in ["transformer", "vae", "text_encoder", "tokenizer"] {
        std::fs::create_dir_all(dir.join(sub)).unwrap();
    }
    std::fs::write(
        dir.join("transformer/model.safetensors"),
        b"\xff\xff\xff\xff\xff\xff\xff\x7fjunk",
    )
    .unwrap();
    std::fs::write(dir.join("vae/model.safetensors"), b"").unwrap();
    std::fs::write(dir.join("text_encoder/model.safetensors"), b"").unwrap();
    std::fs::write(dir.join("tokenizer/tokenizer.json"), b"{}").unwrap();
    dir
}

#[tokio::test]
async fn no_description_or_model_path_in_errors_or_telemetry() {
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

    // Missing parts.
    let missing = root.path().join(DIR).join("absent");
    let e = LocalGenerator::builder(&missing)
        .build(CancellationToken::new())
        .await
        .unwrap_err();
    assert_eq!(e, LoadError::MissingFile("transformer weights"));
    seen.push(format!("{e} {e:?}"));

    // Unreadable weights.
    let dir = broken_model_dir(root.path());
    let e = LocalGenerator::builder(&dir)
        .build(CancellationToken::new())
        .await
        .unwrap_err();
    assert!(matches!(e, LoadError::BadWeights(_)), "{e:?}");
    seen.push(format!("{e} {e:?}"));

    // Cancelled before loading.
    let cancel = CancellationToken::new();
    cancel.cancel();
    let e = LocalGenerator::builder(&dir)
        .build(cancel)
        .await
        .unwrap_err();
    seen.push(format!("{e} {e:?}"));

    // Requests' Debug output.
    let req = UpscaleRequest::new(bytes::Bytes::from_static(b"x"), 2048, 2048, PROMPT)
        .refine_prompt(REFINE);
    seen.push(format!("{req:?}"));

    for text in &seen {
        assert_clean("an error or request", text);
    }
    let log = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
    assert!(
        log.contains("imagegen.local.load"),
        "the load span was recorded: {log}"
    );
    assert_clean("telemetry", &log);
}
