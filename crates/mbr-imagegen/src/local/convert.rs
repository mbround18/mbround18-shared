//! A bf16 copy of a model directory's transformer, written one tensor at a time.
//!
//! The published Z-Image-Turbo transformer is f32 (23 GB) and loads in about 20 s; its bf16
//! copy is 11.5 GB and loads in about 8 s. The conversion runs on the CPU and never holds more
//! than one tensor in memory.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use half::{bf16, f16};
use serde_json::{Map, Value};

use super::errors::LoadError;
use super::weights::{Shard, StoredDtype};

/// What [`convert_to_bf16`] wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct ConvertReport {
    /// Tensors written across every shard.
    pub tensors: usize,
    /// Bytes written across every shard, headers included.
    pub bytes_written: u64,
}

/// Writes a copy of the model directory `src` to `dst` with the transformer in bf16.
///
/// Every other part (`vae/`, `text_encoder/`, `tokenizer/`, configs) is linked on Unix
/// and copied elsewhere. `dst` must not exist yet.
///
/// # Errors
/// [`LoadError::MissingFile`] when `src` has no transformer; [`LoadError::BadWeights`] when a
/// shard cannot be read or `dst` cannot be written.
pub fn convert_to_bf16(src: &Path, dst: &Path) -> Result<ConvertReport, LoadError> {
    let io = |what: &str| LoadError::BadWeights(format!("the copy could not be written: {what}"));
    if dst.exists() {
        return Err(io("the destination already exists"));
    }
    let tr = src.join("transformer");
    if !tr.is_dir() {
        return Err(LoadError::MissingFile("transformer weights"));
    }
    std::fs::create_dir_all(dst.join("transformer")).map_err(|_| io("transformer directory"))?;
    let mut report = ConvertReport {
        tensors: 0,
        bytes_written: 0,
    };
    let entries =
        std::fs::read_dir(&tr).map_err(|_| LoadError::MissingFile("transformer weights"))?;
    for entry in entries {
        let path = entry.map_err(|_| io("listing"))?.path();
        let Some(name) = path.file_name() else {
            continue;
        };
        let out = dst.join("transformer").join(name);
        if path.extension().is_some_and(|x| x == "safetensors") {
            let (n, bytes) = convert_shard(&path, &out)?;
            report.tensors += n;
            report.bytes_written += bytes;
        } else {
            std::fs::copy(&path, &out).map_err(|_| io("transformer config"))?;
        }
    }
    for entry in std::fs::read_dir(src).map_err(|_| io("source listing"))? {
        let path = entry.map_err(|_| io("listing"))?.path();
        let Some(name) = path.file_name() else {
            continue;
        };
        if name == "transformer" {
            continue;
        }
        link_or_copy(&path, &dst.join(name)).map_err(|_| io("a model part"))?;
    }
    Ok(report)
}

#[cfg(unix)]
fn link_or_copy(from: &Path, to: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(std::fs::canonicalize(from)?, to)
}

#[cfg(not(unix))]
fn link_or_copy(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_dir() {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            link_or_copy(&entry.path(), &to.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(from, to).map(|_| ())
    }
}

/// Converts one shard into `out` (written beside it, then renamed). Returns the tensor count
/// and the bytes written.
pub(crate) fn convert_shard(src: &Path, out: &Path) -> Result<(usize, u64), LoadError> {
    let io = || LoadError::BadWeights("the copy could not be written".to_owned());
    let shard = Shard::open(src)?;
    let mut header = Map::new();
    if let Some(meta) = &shard.metadata {
        header.insert("__metadata__".to_owned(), meta.clone());
    }
    let mut offset = 0_u64;
    for t in &shard.tensors {
        let len = t.shape.iter().product::<usize>() as u64 * StoredDtype::BF16.size() as u64;
        header.insert(
            t.name.clone(),
            serde_json::json!({
                "dtype": StoredDtype::BF16.name(),
                "shape": t.shape,
                "data_offsets": [offset, offset + len],
            }),
        );
        offset += len;
    }
    let mut head = serde_json::to_vec(&Value::Object(header)).map_err(|_| io())?;
    while !head.len().is_multiple_of(8) {
        head.push(b' ');
    }

    let tmp = out.with_extension("safetensors.part");
    let file = File::create(&tmp).map_err(|_| io())?;
    let mut w = BufWriter::with_capacity(8 << 20, file);
    w.write_all(&(head.len() as u64).to_le_bytes())
        .map_err(|_| io())?;
    w.write_all(&head).map_err(|_| io())?;
    let reader = File::open(src).map_err(|_| io())?;
    for t in &shard.tensors {
        let raw = shard.read_bytes(&reader, t)?;
        w.write_all(&to_bf16(&raw, t.dtype)).map_err(|_| io())?;
    }
    w.into_inner()
        .map_err(|_| io())?
        .sync_all()
        .map_err(|_| io())?;
    std::fs::rename(&tmp, out).map_err(|_| io())?;
    Ok((shard.tensors.len(), 8 + head.len() as u64 + offset))
}

/// Little-endian `dtype` bytes to little-endian bf16 bytes (round to nearest even).
fn to_bf16(raw: &[u8], dtype: StoredDtype) -> Vec<u8> {
    match dtype {
        StoredDtype::BF16 => raw.to_vec(),
        StoredDtype::F32 => raw
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|c| bf16::from_f32(f32::from_le_bytes(*c)).to_le_bytes())
            .collect(),
        StoredDtype::F16 => raw
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|c| bf16::from_f32(f16::from_le_bytes(*c).to_f32()).to_le_bytes())
            .collect(),
        // Exact: every F8_E4M3 value is a bf16 value.
        StoredDtype::F8E4M3 => raw
            .iter()
            .flat_map(|b| bf16::from_f32(super::weights::f8e4m3_value(*b)).to_le_bytes())
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use candle_core::{DType, Device};

    use super::*;
    use crate::local::weights::load_tensors;
    use crate::local::weights::tests::write_fixture;

    #[test]
    fn shards_convert_to_bf16_with_the_same_values() {
        let dir = tempfile::tempdir().expect("tempdir");
        let src = dir.path().join("in.safetensors");
        let out = dir.path().join("out.safetensors");
        let values = vec![1.0, -2.5, 3.140_625, 1e-3, 65_504.0, -0.0];
        write_fixture(
            &src,
            &[("w", vec![2, 3], values.clone()), ("b", vec![1], vec![0.5])],
        );
        let (n, bytes) = convert_shard(&src, &out).expect("convert");
        assert_eq!(n, 2);
        assert_eq!(bytes, std::fs::metadata(&out).expect("meta").len());

        let shard = Shard::open(&out).expect("valid safetensors");
        assert!(shard.tensors.iter().all(|t| t.dtype == StoredDtype::BF16));
        let (map, _) = load_tensors(&[out], DType::F32, &Device::Cpu).expect("load");
        let got = map["w"]
            .flatten_all()
            .and_then(|t| t.to_vec1::<f32>())
            .expect("w");
        let want: Vec<f32> = values.iter().map(|&v| bf16::from_f32(v).to_f32()).collect();
        assert_eq!(got, want);
    }

    #[test]
    fn directories_convert_and_link_the_rest() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (src, dst) = (dir.path().join("src"), dir.path().join("dst"));
        std::fs::create_dir_all(src.join("transformer")).expect("mkdir");
        std::fs::create_dir_all(src.join("vae")).expect("mkdir");
        write_fixture(
            &src.join("transformer/a.safetensors"),
            &[("x", vec![2], vec![1.0, 2.0])],
        );
        std::fs::write(src.join("transformer/config.json"), b"{}").expect("config");
        std::fs::write(src.join("vae/config.json"), b"{}").expect("vae");
        let report = convert_to_bf16(&src, &dst).expect("convert");
        assert_eq!(report.tensors, 1);
        assert!(dst.join("transformer/a.safetensors").is_file());
        assert!(dst.join("transformer/config.json").is_file());
        assert!(dst.join("vae/config.json").is_file());
        assert!(
            convert_to_bf16(&src, &dst).is_err(),
            "refuses an existing destination"
        );
    }
}
