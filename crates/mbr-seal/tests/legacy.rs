//! T055: the three pre-MS1 writers re-implemented here; the readers must open their output.
#![allow(clippy::unwrap_used, clippy::expect_used)]
#![cfg(all(feature = "legacy", feature = "unbound-aad"))]

use base64::Engine as _;
use chacha20poly1305::aead::{Aead as _, Payload};
use chacha20poly1305::{Key, KeyInit as _, XChaCha20Poly1305, XNonce};
use mbr_seal::{KeyRing, Legacy, MasterKey, RecordBinding, SealError, Sealer, legacy};
use mbr_testkit_http::capture_logs;

const KEY: [u8; 32] = [0x42; 32];

fn enc(key: &[u8; 32], nonce: &[u8; 24], aad: &[u8], pt: &[u8]) -> Vec<u8> {
    XChaCha20Poly1305::new(&Key::from(*key))
        .encrypt(&XNonce::from(*nonce), Payload { msg: pt, aad })
        .unwrap()
}

/// finops `security.rs`: `0x01 || nonce || ct`, AAD = caller bytes.
fn finops_seal(key: &[u8; 32], aad: &[u8], pt: &[u8]) -> Vec<u8> {
    let nonce = [0x10u8; 24];
    let mut out = vec![0x01];
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&enc(key, &nonce, aad, pt));
    out
}

/// fathom `KS1`: data key wrapped under the master, both layers with the caller's AAD.
fn fathom_seal(key: &[u8; 32], aad: &[u8], pt: &[u8]) -> Vec<u8> {
    let dk = [0x77u8; 32];
    let wrap_nonce = [0x20u8; 24];
    let nonce = [0x30u8; 24];
    let mut out = b"KS1".to_vec();
    out.extend_from_slice(&wrap_nonce);
    out.extend_from_slice(&enc(key, &wrap_nonce, aad, &dk));
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&enc(&dk, &nonce, aad, pt));
    out
}

/// viki: `v1:<b64 nonce>:<b64 ct>`, no AAD.
fn viki_seal(key: &[u8; 32], pt: &[u8]) -> String {
    let nonce = [0x40u8; 24];
    let e = base64::engine::general_purpose::STANDARD;
    format!(
        "v1:{}:{}",
        e.encode(nonce),
        e.encode(enc(key, &nonce, b"", pt))
    )
}

#[test]
fn finops_v1_reader() {
    let key = MasterKey::from_bytes(KEY);
    let blob = finops_seal(&KEY, b"row-9", b"finops plaintext");
    assert_eq!(
        legacy::open_finops_v1(&key, b"row-9", &blob)
            .unwrap()
            .as_slice(),
        b"finops plaintext"
    );
    assert!(matches!(
        legacy::open_finops_v1(&key, b"row-8", &blob),
        Err(SealError::Tampered)
    ));
    let mut wrong_version = blob.clone();
    wrong_version[0] = 0x02;
    assert!(matches!(
        legacy::open_finops_v1(&key, b"row-9", &wrong_version),
        Err(SealError::Malformed(_))
    ));
    assert!(matches!(
        legacy::open_finops_v1(&key, b"row-9", &blob[..30]),
        Err(SealError::Malformed(_))
    ));
}

#[test]
fn fathom_ks1_reader() {
    let key = MasterKey::from_bytes(KEY);
    let blob = fathom_seal(&KEY, b"fathom-aad", b"fathom plaintext");
    assert_eq!(
        legacy::open_fathom_ks1(&key, b"fathom-aad", &blob)
            .unwrap()
            .as_slice(),
        b"fathom plaintext"
    );
    assert!(matches!(
        legacy::open_fathom_ks1(&key, b"other", &blob),
        Err(SealError::Tampered)
    ));
    let mut bad_magic = blob.clone();
    bad_magic[..3].copy_from_slice(b"MS1");
    assert!(matches!(
        legacy::open_fathom_ks1(&key, b"fathom-aad", &bad_magic),
        Err(SealError::Malformed(_))
    ));
    // The MS1 reader does not accept a KS1 blob either.
    let s = Sealer::builder(KeyRing::new(1, MasterKey::from_bytes(KEY))).build();
    let binding = RecordBinding {
        table: "t",
        id: "1",
        tenant: None,
        schema_version: 0,
    };
    assert!(matches!(
        s.open(&binding, &blob),
        Err(SealError::Malformed("header"))
    ));
}

#[test]
fn viki_v1_reader_and_unbound_builder_warning() {
    let key = MasterKey::from_bytes(KEY);
    let value = viki_seal(&KEY, b"viki plaintext");
    assert_eq!(
        Legacy::viki_v1(&key, &value).unwrap().as_slice(),
        b"viki plaintext"
    );
    assert!(matches!(
        Legacy::viki_v1(&MasterKey::from_bytes([1; 32]), &value),
        Err(SealError::Tampered)
    ));
    for bad in ["v2:a:b", "v1:nocolon", "v1:!!:AAAA", "v1:AAAA:AAAA"] {
        assert!(
            matches!(Legacy::viki_v1(&key, bad), Err(SealError::Malformed(_))),
            "{bad}"
        );
    }

    // Through the sealer: refused until `unbound_aad()`; the builder warns once per process.
    let strict = Sealer::builder(KeyRing::new(1, MasterKey::from_bytes(KEY))).build();
    assert!(matches!(
        strict.open_viki_v1(&value),
        Err(SealError::Config(_))
    ));

    let logs = capture_logs();
    let loose = Sealer::builder(KeyRing::new(1, MasterKey::from_bytes(KEY)))
        .unbound_aad()
        .build();
    let _again = Sealer::builder(KeyRing::new(1, MasterKey::from_bytes(KEY)))
        .unbound_aad()
        .build();
    logs.assert_once(tracing::Level::WARN, "unbound AAD");
    assert_eq!(
        loose.open_viki_v1(&value).unwrap().as_slice(),
        b"viki plaintext"
    );

    // Migration: open legacy, seal as MS1; the output is always MS1.
    let binding = RecordBinding {
        table: "settings",
        id: "k",
        tenant: None,
        schema_version: 1,
    };
    let pt = loose.open_viki_v1(&value).unwrap();
    let ms1 = loose.seal(&binding, &pt).unwrap();
    assert_eq!(&ms1[..3], b"MS1");
    assert_eq!(
        loose.open(&binding, &ms1).unwrap().as_slice(),
        b"viki plaintext"
    );
}
