//! Live checks against the real Hub (ignored; run with `MODELS_LIVE=1 … -- --ignored`).
//!
//! Pins and downloads a tiny public test repository into a temporary hub, then, when Python's
//! `huggingface_hub` is installed, loads the same snapshot with it offline (SC-007).
#![cfg(feature = "download")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_models::{Fetch, Manifest, Store};

const REPO: &str = "hf-internal-testing/tiny-random-bert";

#[tokio::test]
#[ignore = "needs the internet; set MODELS_LIVE=1"]
async fn pin_ensure_and_python_reads_it() {
    if std::env::var("MODELS_LIVE").is_err() {
        eprintln!("MODELS_LIVE is not set; skipping");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let hub = tmp.path().join("hub");
    let store = Store::builder()
        .hub(&hub)
        .records(tmp.path().join("mbr"))
        .no_token()
        .finish()
        .unwrap();
    let m = Manifest::pin(
        &store,
        REPO,
        "main",
        "tiny-bert",
        &["config.json", "*.safetensors"],
    )
    .await
    .unwrap();
    assert!(m.files.iter().any(|f| f.path == "config.json"));
    let inst = store.ensure(&m, &Fetch::default()).await.unwrap();
    assert!(inst.file("config.json").unwrap().is_file());
    assert!(store.verify(&m).await.unwrap().is_ok());

    let has_hf = std::process::Command::new("python3")
        .args(["-c", "import huggingface_hub"])
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !has_hf {
        eprintln!("huggingface_hub is not installed; skipping the interop half");
        return;
    }
    let script = format!(
        "import sys; from huggingface_hub import snapshot_download; \
         print(snapshot_download('{REPO}', revision='{}', allow_patterns=['config.json']))",
        m.revision
    );
    let out = std::process::Command::new("python3")
        .args(["-c", &script])
        .env("HF_HUB_CACHE", &hub)
        .env("HF_HUB_OFFLINE", "1")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let printed = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    assert_eq!(std::path::Path::new(&printed), inst.dir());
}
