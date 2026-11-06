//! T051: seal/open, binding and tamper rejection, header inspection, throughput.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use mbr_seal::{KeyRing, MIN_BLOB_LEN, MasterKey, RecordBinding, SealError, Sealer};
use mbr_testkit::FakeRandom;

const BINDING: RecordBinding<'static> = RecordBinding {
    table: "users",
    id: "42",
    tenant: Some("acme"),
    schema_version: 3,
};

fn sealer(seed: u64) -> Sealer {
    Sealer::builder(KeyRing::new(1, MasterKey::from_bytes([0x11; 32])))
        .random(Arc::new(FakeRandom::from_seed(seed)))
        .build()
}

#[test]
fn seal_then_open() {
    let s = sealer(1);
    for pt in [&b""[..], b"x", &[7u8; 4096]] {
        let blob = s.seal(&BINDING, pt).unwrap();
        assert_eq!(&blob[..3], b"MS1");
        assert_eq!(blob.len(), 101 + pt.len() + 16);
        assert_eq!(Sealer::key_version(&blob).unwrap(), 1);
        assert_eq!(s.open(&BINDING, &blob).unwrap().as_slice(), pt);
    }
}

#[test]
fn two_seals_of_the_same_plaintext_differ() {
    let s = sealer(2);
    let a = s.seal(&BINDING, b"same").unwrap();
    let b = s.seal(&BINDING, b"same").unwrap();
    assert_ne!(a, b);
    assert_ne!(a[5..29], b[5..29], "wrap nonces differ");
    assert_ne!(a[77..101], b[77..101], "payload nonces differ");
}

#[test]
fn every_binding_field_is_authenticated() {
    let s = sealer(3);
    let blob = s.seal(&BINDING, b"bound").unwrap();
    let variants = [
        RecordBinding {
            table: "user",
            ..BINDING
        },
        RecordBinding {
            id: "43",
            ..BINDING
        },
        RecordBinding {
            tenant: Some("acm"),
            ..BINDING
        },
        RecordBinding {
            tenant: None,
            ..BINDING
        },
        RecordBinding {
            schema_version: 4,
            ..BINDING
        },
    ];
    for other in variants {
        assert!(
            matches!(s.open(&other, &blob), Err(SealError::Tampered)),
            "{other:?}"
        );
    }
    // tenant None vs Some("") are distinct bindings.
    let none = RecordBinding {
        tenant: None,
        ..BINDING
    };
    let empty = RecordBinding {
        tenant: Some(""),
        ..BINDING
    };
    let blob = s.seal(&none, b"t").unwrap();
    assert!(matches!(s.open(&empty, &blob), Err(SealError::Tampered)));
    assert_eq!(s.open(&none, &blob).unwrap().as_slice(), b"t");
}

#[test]
fn wrong_master_key_is_tampered_not_a_panic() {
    let blob = sealer(4).seal(&BINDING, b"k").unwrap();
    let other = Sealer::builder(KeyRing::new(1, MasterKey::from_bytes([0x22; 32]))).build();
    assert!(matches!(
        other.open(&BINDING, &blob),
        Err(SealError::Tampered)
    ));
}

#[test]
fn every_single_byte_flip_is_rejected() {
    let s = sealer(5);
    let blob = s.seal(&BINDING, &[0xAB; 16]).unwrap();
    for offset in 0..blob.len() {
        let mut bad = blob.clone();
        bad[offset] ^= 0x01;
        let err = s
            .open(&BINDING, &bad)
            .err()
            .unwrap_or_else(|| panic!("offset {offset} opened"));
        match offset {
            0..3 => assert!(
                matches!(err, SealError::Malformed("header")),
                "{offset}: {err:?}"
            ),
            3..5 => assert!(
                matches!(err, SealError::UnknownKeyVersion(_)),
                "{offset}: {err:?}"
            ),
            _ => assert!(matches!(err, SealError::Tampered), "{offset}: {err:?}"),
        }
    }
}

#[test]
fn short_or_foreign_blobs_are_malformed() {
    let s = sealer(6);
    let blob = s.seal(&BINDING, b"").unwrap();
    assert_eq!(blob.len(), MIN_BLOB_LEN);
    for len in [0, 1, 3, 100, 116] {
        assert!(matches!(
            s.open(&BINDING, &blob[..len]),
            Err(SealError::Malformed("header"))
        ));
        assert!(matches!(
            Sealer::key_version(&blob[..len]),
            Err(SealError::Malformed("header"))
        ));
    }
    let mut not_ms1 = blob;
    not_ms1[..3].copy_from_slice(b"KS1");
    assert!(matches!(
        s.open(&BINDING, &not_ms1),
        Err(SealError::Malformed("header"))
    ));
}

#[test]
fn debug_output_is_redacted() {
    let s = sealer(7);
    let text = format!("{s:?}");
    assert!(text.contains("KeyRing"), "{text}");
    assert!(!text.contains("11, 11"), "{text}");
    assert_eq!(
        format!("{:?}", MasterKey::from_bytes([0x11; 32])),
        "MasterKey([REDACTED])"
    );
}

#[cfg(not(debug_assertions))]
#[test]
fn ten_mib_round_trip_under_100ms() {
    let s = Sealer::builder(KeyRing::new(1, MasterKey::from_bytes([0x33; 32]))).build();
    let pt = vec![0x5Au8; 10 << 20];
    let start = std::time::Instant::now();
    let blob = s.seal(&BINDING, &pt).unwrap();
    let back = s.open(&BINDING, &blob).unwrap();
    let took = start.elapsed();
    assert_eq!(back.len(), pt.len());
    assert!(took < std::time::Duration::from_millis(100), "{took:?}");
}
