//! T052: a ring with v1 (retired) and v2 (primary); `rewrap` moves blobs without re-encrypting.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use mbr_seal::{KeyRing, MasterKey, RecordBinding, SealError, Sealer};
use mbr_testkit::FakeRandom;

const BINDING: RecordBinding<'static> = RecordBinding {
    table: "cards",
    id: "c-1",
    tenant: None,
    schema_version: 1,
};

fn k(v: u8) -> MasterKey {
    MasterKey::from_bytes([v; 32])
}

#[test]
fn rewrap_moves_v1_blob_to_v2_preserving_payload() {
    let v1_only = Sealer::builder(KeyRing::new(1, k(1)))
        .random(Arc::new(FakeRandom::from_seed(1)))
        .build();
    let blob_v1 = v1_only.seal(&BINDING, b"4111 1111 1111 1111").unwrap();

    let ring = KeyRing::new(2, k(2)).with_retired(1, k(1)).unwrap();
    assert_eq!(ring.primary_version(), 2);
    assert_eq!(ring.versions().collect::<Vec<_>>(), vec![1, 2]);
    let rotated = Sealer::builder(ring)
        .random(Arc::new(FakeRandom::from_seed(2)))
        .build();

    // Retired key still opens.
    assert_eq!(
        rotated.open(&BINDING, &blob_v1).unwrap().as_slice(),
        b"4111 1111 1111 1111"
    );

    let blob_v2 = rotated.rewrap(&BINDING, &blob_v1).unwrap();
    assert_eq!(Sealer::key_version(&blob_v2).unwrap(), 2);
    assert_eq!(blob_v2.len(), blob_v1.len());
    assert_eq!(&blob_v2[..3], b"MS1");
    assert_eq!(&blob_v2[77..], &blob_v1[77..], "nonce || ct untouched");
    assert_ne!(
        &blob_v2[5..77],
        &blob_v1[5..77],
        "wrap nonce and wrapped dk rewritten"
    );

    // A ring with only v2 opens the rewrapped blob but not the original.
    let v2_only = Sealer::builder(KeyRing::new(2, k(2))).build();
    assert_eq!(
        v2_only.open(&BINDING, &blob_v2).unwrap().as_slice(),
        b"4111 1111 1111 1111"
    );
    assert!(matches!(
        v2_only.open(&BINDING, &blob_v1),
        Err(SealError::UnknownKeyVersion(1))
    ));

    // Rewrap under the wrong binding is refused (the wrap AAD carries the binding).
    let other = RecordBinding {
        id: "c-2",
        ..BINDING
    };
    assert!(matches!(
        rotated.rewrap(&other, &blob_v1),
        Err(SealError::Tampered)
    ));
}

#[test]
fn rewrap_of_primary_blob_is_identity() {
    let s = Sealer::builder(KeyRing::new(2, k(2))).build();
    let blob = s.seal(&BINDING, b"x").unwrap();
    assert_eq!(s.rewrap(&BINDING, &blob).unwrap(), blob);
}

#[test]
fn unknown_version_is_reported() {
    let s = Sealer::builder(KeyRing::new(7, k(7))).build();
    let blob = s.seal(&BINDING, b"x").unwrap();
    let other = Sealer::builder(KeyRing::new(8, k(8))).build();
    assert!(matches!(
        other.open(&BINDING, &blob),
        Err(SealError::UnknownKeyVersion(7))
    ));
    assert!(matches!(
        other.rewrap(&BINDING, &blob),
        Err(SealError::UnknownKeyVersion(7))
    ));
}
