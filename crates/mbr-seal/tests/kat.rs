//! T054: known-answer vectors from `tests/vectors/ms1.json`.
//!
//! Regenerate with `cargo test -p mbr-seal --test kat -- --ignored generate_vectors` after an
//! intentional format change (there should never be one for MS1).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use mbr_seal::{KeyRing, MasterKey, RecordBinding, SealError, Sealer};
use mbr_testkit::FakeRandom;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

const VECTORS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/vectors/ms1.json");
const SEED: u64 = 7;

#[derive(Debug, Serialize, Deserialize)]
struct Binding {
    table: String,
    id: String,
    tenant: Option<String>,
    schema_version: u32,
}

#[derive(Debug, Serialize, Deserialize)]
struct Fill {
    byte: u8,
    len: usize,
}

#[derive(Debug, Serialize, Deserialize)]
struct Vector {
    name: String,
    binding: Binding,
    key_version: u16,
    /// Short plaintexts inline; long ones as a fill pattern.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    plaintext_hex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    plaintext_fill: Option<Fill>,
    /// Short blobs inline; long ones as a SHA-256 of the blob.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    blob_hex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    blob_sha256: Option<String>,
}

impl Vector {
    fn plaintext(&self) -> Vec<u8> {
        match (&self.plaintext_hex, &self.plaintext_fill) {
            (Some(h), None) => hex::decode(h).unwrap(),
            (None, Some(f)) => vec![f.byte; f.len],
            other => panic!("{}: bad plaintext spec {other:?}", self.name),
        }
    }
    fn binding(&self) -> RecordBinding<'_> {
        RecordBinding {
            table: &self.binding.table,
            id: &self.binding.id,
            tenant: self.binding.tenant.as_deref(),
            schema_version: self.binding.schema_version,
        }
    }
}

fn master() -> MasterKey {
    let mut k = [0u8; 32];
    for (i, b) in k.iter_mut().enumerate() {
        *b = u8::try_from(i).unwrap();
    }
    MasterKey::from_bytes(k)
}

fn sealer(version: u16) -> Sealer {
    Sealer::builder(KeyRing::new(version, master()))
        .random(Arc::new(FakeRandom::from_seed(SEED)))
        .build()
}

fn specs() -> Vec<Vector> {
    let b = |table: &str, id: &str, tenant: Option<&str>, schema_version: u32| Binding {
        table: table.into(),
        id: id.into(),
        tenant: tenant.map(Into::into),
        schema_version,
    };
    let v = |name: &str, binding: Binding, key_version: u16, pt: &[u8]| Vector {
        name: name.into(),
        binding,
        key_version,
        plaintext_hex: Some(hex::encode(pt)),
        plaintext_fill: None,
        blob_hex: None,
        blob_sha256: None,
    };
    vec![
        v("empty", b("users", "1", None, 1), 1, b""),
        v("one-byte", b("users", "1", None, 1), 1, b"A"),
        v(
            "tenant",
            b("users", "1", Some("acme"), 1),
            1,
            b"hello, tenant",
        ),
        v(
            "tenant-empty",
            b("users", "1", Some(""), 1),
            1,
            b"hello, tenant",
        ),
        v("schema-0", b("users", "1", None, 0), 1, b"zero"),
        v("schema-max", b("users", "1", None, u32::MAX), 1, b"max"),
        v(
            "key-65535",
            b("users", "1", None, 1),
            u16::MAX,
            b"last version",
        ),
        v(
            "utf8-fields",
            b("ünïcödé", "ид-1", Some("租户"), 2),
            1,
            b"utf8",
        ),
        Vector {
            name: "one-mib".into(),
            binding: b("blobs", "big", None, 1),
            key_version: 1,
            plaintext_hex: None,
            plaintext_fill: Some(Fill {
                byte: 0xA5,
                len: 1 << 20,
            }),
            blob_hex: None,
            blob_sha256: None,
        },
    ]
}

#[test]
#[ignore = "writes tests/vectors/ms1.json; run once after an intentional format change"]
fn generate_vectors() {
    let mut out = specs();
    for v in &mut out {
        let blob = sealer(v.key_version)
            .seal(&v.binding(), &v.plaintext())
            .unwrap();
        if v.plaintext_fill.is_some() {
            v.blob_sha256 = Some(hex::encode(Sha256::digest(&blob)));
        } else {
            v.blob_hex = Some(hex::encode(&blob));
        }
    }
    std::fs::write(VECTORS, serde_json::to_string_pretty(&out).unwrap() + "\n").unwrap();
}

fn load() -> Vec<Vector> {
    serde_json::from_str(&std::fs::read_to_string(VECTORS).unwrap()).unwrap()
}

#[test]
fn vectors_cover_the_contract() {
    let names: Vec<String> = load().into_iter().map(|v| v.name).collect();
    for want in [
        "empty",
        "one-byte",
        "one-mib",
        "tenant",
        "tenant-empty",
        "schema-0",
        "schema-max",
        "key-65535",
    ] {
        assert!(names.iter().any(|n| n == want), "missing vector {want}");
    }
}

#[test]
fn seal_reproduces_every_vector() {
    for v in load() {
        let blob = sealer(v.key_version)
            .seal(&v.binding(), &v.plaintext())
            .unwrap();
        match (&v.blob_hex, &v.blob_sha256) {
            (Some(h), _) => assert_eq!(hex::encode(&blob), *h, "{}", v.name),
            (None, Some(d)) => assert_eq!(hex::encode(Sha256::digest(&blob)), *d, "{}", v.name),
            (None, None) => panic!("{}: no expected blob", v.name),
        }
        assert_eq!(&blob[..3], b"MS1", "{}", v.name);
        assert_eq!(
            u16::from_be_bytes([blob[3], blob[4]]),
            v.key_version,
            "{}",
            v.name
        );
    }
}

#[test]
fn open_accepts_every_vector() {
    for v in load() {
        let Some(h) = &v.blob_hex else { continue };
        let blob = hex::decode(h).unwrap();
        let s = Sealer::builder(KeyRing::new(v.key_version, master())).build();
        assert_eq!(Sealer::key_version(&blob).unwrap(), v.key_version);
        assert_eq!(
            s.open(&v.binding(), &blob).unwrap().as_slice(),
            v.plaintext(),
            "{}",
            v.name
        );
    }
}

#[test]
fn every_offset_of_the_short_vector_is_rejected() {
    let v = load().into_iter().find(|v| v.name == "one-byte").unwrap();
    let blob = hex::decode(v.blob_hex.as_ref().unwrap()).unwrap();
    let s = Sealer::builder(KeyRing::new(1, master())).build();
    for offset in 0..blob.len() {
        for bit in 0..8 {
            let mut bad = blob.clone();
            bad[offset] ^= 1 << bit;
            let err = s.open(&v.binding(), &bad).expect_err("flipped blob opened");
            match offset {
                0..3 => assert!(
                    matches!(err, SealError::Malformed("header")),
                    "{offset}/{bit}"
                ),
                3..5 => assert!(
                    matches!(err, SealError::UnknownKeyVersion(_)),
                    "{offset}/{bit}"
                ),
                _ => assert!(
                    matches!(err, SealError::Tampered),
                    "{offset}/{bit}: {err:?}"
                ),
            }
        }
    }
}
