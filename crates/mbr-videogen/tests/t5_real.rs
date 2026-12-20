//! T044: the real T5-XXL encoder on the CPU. `#[ignore]`: needs `MBR_VIDEOGEN_MODEL_DIR`
//! and about 5 GB of RAM. It prints the encode time as `LEDGER` lines. With
//! `MBR_VIDEOGEN_T5_REF=<file>`, it writes the embedding there if the file is missing, and
//! otherwise compares against it. That is how a change to the encoder is checked against
//! the previous build.
#![cfg(feature = "local")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)]

use std::path::PathBuf;
use std::time::Instant;

use candle_core::{Device, IndexOp, Tensor};
use mbr_videogen::local::Variant;
use mbr_videogen::local::ltx::weights::ModelFiles;

const FOX: &str = "A red fox trots through fresh snow in a birch forest at golden hour, \
                   its breath steaming, the camera tracking alongside at low height";

#[test]
#[ignore = "needs MBR_VIDEOGEN_MODEL_DIR and ~5 GB of RAM"]
fn t5_xxl_encode_time_and_agreement() {
    let Some(dir) = std::env::var_os("MBR_VIDEOGEN_MODEL_DIR") else {
        eprintln!("MBR_VIDEOGEN_MODEL_DIR is not set: skipping");
        return;
    };
    let started = Instant::now();
    let (t5, tokenizer) = ModelFiles::locate(&PathBuf::from(dir), Variant::Ltx2b)
        .unwrap()
        .load_text_encoder()
        .unwrap();
    eprintln!("LEDGER t5_load_s={:.2}", started.elapsed().as_secs_f64());
    let ids = tokenizer.encode(FOX, true).unwrap().get_ids().to_vec();
    let real = ids.len();
    let mut padded = ids.clone();
    padded.resize(128, 0);
    let mut mask = vec![1_u32; real];
    mask.resize(128, 0);

    let started = Instant::now();
    let full = t5
        .forward(
            &Tensor::from_vec(padded, (1, 128), &Device::Cpu).unwrap(),
            Some(&Tensor::from_vec(mask, (1, 128), &Device::Cpu).unwrap()),
        )
        .unwrap()
        .i((0, 0..real, ..))
        .unwrap();
    let padded_s = started.elapsed().as_secs_f64();
    let started = Instant::now();
    let trimmed = t5
        .forward(
            &Tensor::from_vec(ids, (1, real), &Device::Cpu).unwrap(),
            None,
        )
        .unwrap()
        .i(0)
        .unwrap();
    let trimmed_s = started.elapsed().as_secs_f64();
    eprintln!("LEDGER t5_tokens={real} t5_padded_128_s={padded_s:.2} t5_trimmed_s={trimmed_s:.2}");

    let rows = |t: &Tensor| t.to_vec2::<f32>().unwrap();
    let cos = |a: &[f32], b: &[f32]| {
        let dot: f64 = a
            .iter()
            .zip(b)
            .map(|(x, y)| f64::from(*x) * f64::from(*y))
            .sum();
        let na: f64 = a.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>().sqrt();
        let nb: f64 = b.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>().sqrt();
        dot / (na * nb)
    };
    let worst = |a: &Tensor, b: &Tensor| {
        rows(a)
            .iter()
            .zip(rows(b))
            .map(|(x, y)| cos(x, &y))
            .fold(1.0_f64, f64::min)
    };
    let within = worst(&full, &trimmed);
    eprintln!("LEDGER t5_trim_min_cosine={within:.6}");

    if let Some(path) = std::env::var_os("MBR_VIDEOGEN_T5_REF") {
        let path = PathBuf::from(path);
        if path.is_file() {
            let bytes = std::fs::read(&path).unwrap();
            let floats: Vec<f32> = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| f32::from_le_bytes(*c))
                .collect();
            let reference = Tensor::from_vec(floats, full.dims2().unwrap(), &Device::Cpu).unwrap();
            let against = worst(&reference, &trimmed);
            let padded_against = worst(&reference, &full);
            eprintln!(
                "LEDGER t5_vs_reference_min_cosine={against:.6} padded_vs_reference={padded_against:.6}"
            );
            assert!(
                against > 0.99,
                "the encoding moved from the reference: {against}"
            );
        } else {
            let floats = full.flatten_all().unwrap().to_vec1::<f32>().unwrap();
            let bytes: Vec<u8> = floats.iter().flat_map(|f| f.to_le_bytes()).collect();
            std::fs::write(&path, bytes).unwrap();
            eprintln!("wrote the reference to {}", path.display());
        }
    }
    assert!(within > 0.9999, "trimming changed the encoding: {within}");
}
