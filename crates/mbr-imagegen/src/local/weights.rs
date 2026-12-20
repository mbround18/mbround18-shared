//! A safe, streaming reader for `.safetensors` files, and the model fingerprint.
//!
//! The framework's fast loader memory-maps the file, which needs `unsafe`; its safe loader reads
//! a whole multi-gigabyte shard into host memory. This reader parses the header and then reads
//! one tensor at a time with positioned reads, so host memory peaks at the largest tensor.

use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use candle_core::{DType, Device, Tensor};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::errors::LoadError;

/// Headers larger than this are refused (real model headers are well under 1 MiB).
const MAX_HEADER: u64 = 64 << 20;

/// Element type of a stored tensor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StoredDtype {
    F32,
    F16,
    BF16,
    /// 8-bit float, 4 exponent bits and 3 mantissa bits (`F8_E4M3`, the "FN" variant).
    F8E4M3,
}

impl StoredDtype {
    fn parse(s: &str) -> Option<Self> {
        match s {
            "F32" => Some(Self::F32),
            "F16" => Some(Self::F16),
            "BF16" => Some(Self::BF16),
            "F8_E4M3" => Some(Self::F8E4M3),
            _ => None,
        }
    }

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::F32 => "F32",
            Self::F16 => "F16",
            Self::BF16 => "BF16",
            Self::F8E4M3 => "F8_E4M3",
        }
    }

    pub(crate) const fn size(self) -> usize {
        match self {
            Self::F32 => 4,
            Self::F16 | Self::BF16 => 2,
            Self::F8E4M3 => 1,
        }
    }

    const fn candle(self) -> DType {
        match self {
            Self::F32 => DType::F32,
            Self::F16 => DType::F16,
            Self::BF16 => DType::BF16,
            Self::F8E4M3 => DType::F8E4M3,
        }
    }
}

/// One tensor's entry in a header; offsets are relative to the end of the header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TensorEntry {
    pub(crate) name: String,
    pub(crate) dtype: StoredDtype,
    pub(crate) shape: Vec<usize>,
    pub(crate) start: u64,
    pub(crate) end: u64,
}

/// A parsed `.safetensors` header.
#[derive(Debug, Clone)]
pub(crate) struct Shard {
    /// The raw header bytes (JSON), as stored.
    pub(crate) header: Vec<u8>,
    /// Optional `__metadata__` string map.
    pub(crate) metadata: Option<Value>,
    /// Entries in data order.
    pub(crate) tensors: Vec<TensorEntry>,
    /// File size in bytes.
    pub(crate) size: u64,
}

impl Shard {
    /// Byte offset of the data section.
    pub(crate) const fn data_start(&self) -> u64 {
        8 + self.header.len() as u64
    }

    /// Parses `path`'s header.
    pub(crate) fn open(path: &Path) -> Result<Self, LoadError> {
        let bad = |why: &str| LoadError::BadWeights(why.to_owned());
        let mut file = File::open(path).map_err(|_| bad("a weights file could not be opened"))?;
        let size = file
            .metadata()
            .map_err(|_| bad("a weights file could not be read"))?
            .len();
        let mut len = [0_u8; 8];
        file.read_exact(&mut len)
            .map_err(|_| bad("a weights file is too short"))?;
        let n = u64::from_le_bytes(len);
        if n > MAX_HEADER || n + 8 > size {
            return Err(bad("a weights header is too large"));
        }
        let mut header = vec![0_u8; usize::try_from(n).map_err(|_| bad("header size"))?];
        file.read_exact(&mut header)
            .map_err(|_| bad("a weights header is truncated"))?;
        let json: Value =
            serde_json::from_slice(&header).map_err(|_| bad("a weights header is not JSON"))?;
        let obj = json
            .as_object()
            .ok_or_else(|| bad("a weights header is not an object"))?;

        let mut metadata = None;
        let mut tensors = Vec::with_capacity(obj.len());
        for (name, entry) in obj {
            if name == "__metadata__" {
                metadata = Some(entry.clone());
                continue;
            }
            let dtype = entry
                .get("dtype")
                .and_then(Value::as_str)
                .and_then(StoredDtype::parse)
                .ok_or_else(|| bad("a tensor has an unsupported dtype"))?;
            let shape = entry
                .get("shape")
                .and_then(Value::as_array)
                .and_then(|a| {
                    a.iter()
                        .map(|v| v.as_u64().and_then(|u| usize::try_from(u).ok()))
                        .collect()
                })
                .ok_or_else(|| bad("a tensor has a bad shape"))?;
            let (start, end) = entry
                .get("data_offsets")
                .and_then(Value::as_array)
                .and_then(|a| Some((a.first()?.as_u64()?, a.get(1)?.as_u64()?)))
                .ok_or_else(|| bad("a tensor has bad offsets"))?;
            let t = TensorEntry {
                name: name.clone(),
                dtype,
                shape,
                start,
                end,
            };
            let want = t.shape.iter().product::<usize>() * dtype.size();
            if end < start || usize::try_from(end - start).ok() != Some(want) {
                return Err(bad("a tensor's size does not match its shape"));
            }
            tensors.push(t);
        }
        tensors.sort_by_key(|t| t.start);
        let shard = Self {
            header,
            metadata,
            tensors,
            size,
        };
        if let Some(last) = shard.tensors.last()
            && shard.data_start() + last.end > size
        {
            return Err(bad("a weights file is truncated"));
        }
        Ok(shard)
    }

    /// Reads one tensor's raw bytes with a positioned read.
    pub(crate) fn read_bytes(&self, file: &File, t: &TensorEntry) -> Result<Vec<u8>, LoadError> {
        let len = usize::try_from(t.end - t.start)
            .map_err(|_| LoadError::BadWeights("tensor too large".to_owned()))?;
        let mut buf = vec![0_u8; len];
        read_at(file, &mut buf, self.data_start() + t.start)?;
        Ok(buf)
    }
}

#[cfg(unix)]
fn read_at(file: &File, buf: &mut [u8], offset: u64) -> Result<(), LoadError> {
    use std::os::unix::fs::FileExt;
    file.read_exact_at(buf, offset)
        .map_err(|_| LoadError::BadWeights("a weights file could not be read".to_owned()))
}

#[cfg(not(unix))]
fn read_at(file: &File, buf: &mut [u8], offset: u64) -> Result<(), LoadError> {
    use std::io::{Seek, SeekFrom};
    let mut f = file
        .try_clone()
        .map_err(|_| LoadError::BadWeights("a weights file could not be read".to_owned()))?;
    f.seek(SeekFrom::Start(offset))
        .and_then(|_| f.read_exact(buf))
        .map_err(|_| LoadError::BadWeights("a weights file could not be read".to_owned()))
}

/// The value of one `F8_E4M3` byte.
///
/// This is the "FN" variant: exponent bias 7, subnormals, no infinities, and `0x7f` and
/// `0xff` are NaN. Every byte has one exact `bf16`, so a 256-entry table of these converts
/// fp8 weights without fp8 kernels.
#[must_use]
pub fn f8e4m3_value(byte: u8) -> f32 {
    let sign = if byte & 0x80 == 0 { 1.0 } else { -1.0 };
    if byte & 0x7f == 0x7f {
        return f32::NAN;
    }
    let exponent = i32::from((byte >> 3) & 0x0f);
    let mantissa = f32::from(byte & 0x07) / 8.0;
    if exponent == 0 {
        sign * mantissa * 2f32.powi(-6)
    } else {
        sign * (1.0 + mantissa) * 2f32.powi(exponent - 7)
    }
}

/// Loads every tensor of `paths` onto `device` as `dtype`, one tensor at a time. Returns the
/// tensors and the largest single buffer held in host memory.
///
/// # Errors
/// [`LoadError::BadWeights`] for a file that is not valid safetensors, or that stores an
/// `F8_E4M3` tensor (use [`load_tensors_raw_fp8`]); [`LoadError::Device`] when a tensor cannot
/// be placed on `device`.
pub fn load_tensors(
    paths: &[PathBuf],
    dtype: DType,
    device: &Device,
) -> Result<(HashMap<String, Tensor>, usize), LoadError> {
    load(paths, dtype, device, false)
}

/// As [`load_tensors`], but `F8_E4M3` tensors are kept as their stored bytes, as
/// [`DType::U8`]; convert them with [`f8e4m3_value`]. Everything else is cast to `dtype`.
///
/// # Errors
/// As [`load_tensors`], without the fp8 refusal.
pub fn load_tensors_raw_fp8(
    paths: &[PathBuf],
    dtype: DType,
    device: &Device,
) -> Result<(HashMap<String, Tensor>, usize), LoadError> {
    load(paths, dtype, device, true)
}

fn load(
    paths: &[PathBuf],
    dtype: DType,
    device: &Device,
    raw_fp8: bool,
) -> Result<(HashMap<String, Tensor>, usize), LoadError> {
    let mut out = HashMap::new();
    let mut peak = 0;
    for path in paths {
        let shard = Shard::open(path)?;
        let file = File::open(path)
            .map_err(|_| LoadError::BadWeights("a weights file could not be opened".to_owned()))?;
        for t in &shard.tensors {
            let fp8 = t.dtype == StoredDtype::F8E4M3;
            if fp8 && !raw_fp8 {
                return Err(LoadError::BadWeights(format!(
                    "tensor {} is stored as fp8, which this model does not load",
                    t.name
                )));
            }
            let bytes = shard.read_bytes(&file, t)?;
            peak = peak.max(bytes.len());
            let tensor = if fp8 {
                Tensor::from_raw_buffer(&bytes, DType::U8, &t.shape, device)
            } else {
                Tensor::from_raw_buffer(&bytes, t.dtype.candle(), &t.shape, device)
                    .and_then(|x| x.to_dtype(dtype))
            }
            .map_err(|e| LoadError::Device(e.to_string()))?;
            out.insert(t.name.clone(), tensor);
        }
    }
    Ok((out, peak))
}

/// SHA-256 over each file's name relative to `root`, a zero byte, its size (u64 LE) and its
/// header bytes, in the given order; hex.
///
/// # Errors
/// [`LoadError::BadWeights`] for a file that is not valid safetensors.
pub fn fingerprint(root: &Path, paths: &[PathBuf]) -> Result<String, LoadError> {
    let mut hash = Sha256::new();
    for path in paths {
        let shard = Shard::open(path)?;
        let rel = path.strip_prefix(root).unwrap_or(path);
        hash.update(rel.to_string_lossy().as_bytes());
        hash.update([0]);
        hash.update(shard.size.to_le_bytes());
        hash.update(&shard.header);
    }
    Ok(hex::encode(hash.finalize()))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Writes a small safetensors file: `(name, shape, f32 values)`.
    pub(crate) fn write_fixture(path: &Path, tensors: &[(&str, Vec<usize>, Vec<f32>)]) {
        let mut header = serde_json::Map::new();
        let mut data = Vec::new();
        for (name, shape, values) in tensors {
            let start = data.len();
            for v in values {
                data.extend_from_slice(&v.to_le_bytes());
            }
            header.insert(
                (*name).to_owned(),
                serde_json::json!({ "dtype": "F32", "shape": shape, "data_offsets": [start, data.len()] }),
            );
        }
        let mut h = serde_json::to_vec(&Value::Object(header)).expect("json");
        while !h.len().is_multiple_of(8) {
            h.push(b' ');
        }
        let mut file = (h.len() as u64).to_le_bytes().to_vec();
        file.extend_from_slice(&h);
        file.extend_from_slice(&data);
        std::fs::write(path, file).expect("write fixture");
    }

    fn fixture(dir: &Path) -> PathBuf {
        let p = dir.join("tiny.safetensors");
        write_fixture(
            &p,
            &[
                ("a.weight", vec![2, 3], vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]),
                ("b.bias", vec![4], vec![0.5, -0.5, 0.25, -0.25]),
                ("c", vec![1], vec![1e-3]),
            ],
        );
        p
    }

    #[test]
    fn reads_tensors_one_at_a_time() {
        let dir = tempfile::tempdir().expect("tempdir");
        let p = fixture(dir.path());
        let (map, peak) = load_tensors(&[p], DType::F32, &Device::Cpu).expect("load");
        assert_eq!(map.len(), 3);
        let a = map["a.weight"].to_vec2::<f32>().expect("a");
        assert_eq!(a, vec![vec![1.0, 2.0, 3.0], vec![4.0, 5.0, 6.0]]);
        assert_eq!(map["b.bias"].dims(), &[4]);
        assert_eq!(peak, 6 * 4, "largest single tensor, not the file");
    }

    #[test]
    fn casts_on_load() {
        let dir = tempfile::tempdir().expect("tempdir");
        let p = fixture(dir.path());
        let (map, _) = load_tensors(&[p], DType::BF16, &Device::Cpu).expect("load");
        assert_eq!(map["a.weight"].dtype(), DType::BF16);
    }

    #[test]
    fn refuses_truncated_and_mismatched_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let p = fixture(dir.path());
        let full = std::fs::read(&p).expect("read");
        std::fs::write(&p, &full[..full.len() - 4]).expect("truncate");
        assert!(matches!(Shard::open(&p), Err(LoadError::BadWeights(_))));
        std::fs::write(&p, [1, 0, 0, 0]).expect("short");
        assert!(matches!(Shard::open(&p), Err(LoadError::BadWeights(_))));
    }

    #[test]
    fn fingerprint_is_stable_and_tracks_headers() {
        let dir = tempfile::tempdir().expect("tempdir");
        let p = fixture(dir.path());
        let a = fingerprint(dir.path(), std::slice::from_ref(&p)).expect("fp");
        assert_eq!(
            a,
            fingerprint(dir.path(), std::slice::from_ref(&p)).expect("fp")
        );
        assert_eq!(a.len(), 64);
        let mut bytes = std::fs::read(&p).expect("read");
        let i = bytes.iter().position(|&b| b == b'a').expect("a name byte");
        bytes[i] = b'z'; // rename a tensor: same size, different header
        std::fs::write(&p, bytes).expect("write");
        assert_ne!(a, fingerprint(dir.path(), &[p]).expect("fp"));
    }

    /// Writes a safetensors file holding one `F8_E4M3` tensor of `bytes` and one `F32` tensor.
    fn write_fp8_fixture(path: &Path, bytes: &[u8]) {
        let f32_start = bytes.len();
        let header = serde_json::json!({
            "w.weight": { "dtype": "F8_E4M3", "shape": [bytes.len()], "data_offsets": [0, bytes.len()] },
            "w.bias": { "dtype": "F32", "shape": [1], "data_offsets": [f32_start, f32_start + 4] },
        })
        .to_string();
        let mut out = (header.len() as u64).to_le_bytes().to_vec();
        out.extend_from_slice(header.as_bytes());
        out.extend_from_slice(bytes);
        out.extend_from_slice(&1.5f32.to_le_bytes());
        std::fs::write(path, out).expect("write");
    }

    #[test]
    fn every_fp8_byte_decodes_as_the_format_defines() {
        // The framework's own CPU conversion is the reference: it does not use our table.
        let all: Vec<u8> = (0..=255).collect();
        let reference = Tensor::from_raw_buffer(&all, DType::F8E4M3, &[256], &Device::Cpu)
            .and_then(|t| t.to_dtype(DType::F32))
            .and_then(|t| t.to_vec1::<f32>())
            .expect("reference");
        for (b, want) in all.iter().zip(reference) {
            let got = f8e4m3_value(*b);
            if want.is_nan() {
                assert!(got.is_nan(), "{b:#04x}");
            } else {
                assert_eq!(got.to_bits(), want.to_bits(), "{b:#04x}");
            }
        }
        assert_eq!(f8e4m3_value(0x38), 1.0);
        assert_eq!(f8e4m3_value(0x7e), 448.0);
        assert_eq!(f8e4m3_value(0x01), 2f32.powi(-9));
        assert_eq!(f8e4m3_value(0xb8), -1.0);
        assert!(f8e4m3_value(0x7f).is_nan() && f8e4m3_value(0xff).is_nan());
    }

    #[test]
    fn the_plain_loader_refuses_fp8_rather_than_misreading_it() {
        let dir = tempfile::tempdir().expect("tmp");
        let p = dir.path().join("w.safetensors");
        write_fp8_fixture(&p, &[0x38, 0xb8, 0x7e]);
        let err = load_tensors(&[p], DType::BF16, &Device::Cpu).expect_err("fp8");
        assert!(
            matches!(&err, LoadError::BadWeights(m) if m.contains("w.weight")),
            "{err:?}"
        );
    }

    #[test]
    fn the_raw_fp8_loader_keeps_the_stored_bytes() {
        let dir = tempfile::tempdir().expect("tmp");
        let p = dir.path().join("w.safetensors");
        write_fp8_fixture(&p, &[0x38, 0xb8, 0x7e]);
        let (t, _) = load_tensors_raw_fp8(&[p], DType::BF16, &Device::Cpu).expect("load");
        let w = &t["w.weight"];
        assert_eq!(w.dtype(), DType::U8);
        assert_eq!(w.to_vec1::<u8>().expect("bytes"), vec![0x38, 0xb8, 0x7e]);
        assert_eq!(t["w.bias"].dtype(), DType::BF16);
    }
}
