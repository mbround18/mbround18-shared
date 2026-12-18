//! 021 US1/US2: credentials users bring themselves, sealed bound to their owner.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use mbr_seal::{
    ExposeSecret, KeyRing, MasterKey, RecordBinding, SealError, Sealer, SecretString, masked_hint,
};
use mbr_testkit::FakeRandom;

const COOKIE: &str = "eyJhbGciOiJIUzI1NiJ9.cobalt-session-7f3a";

const fn binding<'a>(user: &'a str, kind: &'a str) -> RecordBinding<'a> {
    RecordBinding {
        table: "user_credentials",
        id: kind,
        tenant: Some(user),
        schema_version: 1,
    }
}

fn sealer(version: u16, key: u8, seed: u64) -> Sealer {
    Sealer::builder(KeyRing::new(version, MasterKey::from_bytes([key; 32])))
        .random(Arc::new(FakeRandom::from_seed(seed)))
        .build()
}

#[test]
fn round_trips_as_a_secret_string() {
    let s = sealer(1, 1, 1);
    let blob = s
        .seal_secret(&binding("user-a", "dndbeyond"), &SecretString::from(COOKIE))
        .unwrap();
    let opened = s
        .open_secret(&binding("user-a", "dndbeyond"), &blob)
        .unwrap();
    assert_eq!(opened.expose_secret(), COOKIE);
}

#[test]
fn is_the_ms1_format_byte_for_byte() {
    let b = binding("user-a", "dndbeyond");
    let via_secret = sealer(1, 1, 9)
        .seal_secret(&b, &SecretString::from(COOKIE))
        .unwrap();
    let via_bytes = sealer(1, 1, 9).seal(&b, COOKIE.as_bytes()).unwrap();
    assert_eq!(via_secret, via_bytes);
    assert_eq!(&via_secret[..3], b"MS1");
}

#[test]
fn another_owner_kind_row_or_key_cannot_open_it() {
    let s = sealer(1, 1, 1);
    let blob = s
        .seal_secret(&binding("user-a", "dndbeyond"), &SecretString::from(COOKIE))
        .unwrap();
    for wrong in [
        binding("user-b", "dndbeyond"),
        binding("user-a", "github"),
        RecordBinding {
            table: "other_table",
            ..binding("user-a", "dndbeyond")
        },
        RecordBinding {
            tenant: None,
            ..binding("user-a", "dndbeyond")
        },
    ] {
        assert!(
            matches!(s.open_secret(&wrong, &blob), Err(SealError::Tampered)),
            "{wrong:?}"
        );
    }
    let other_bytes = sealer(1, 2, 1);
    assert!(matches!(
        other_bytes.open_secret(&binding("user-a", "dndbeyond"), &blob),
        Err(SealError::Tampered)
    ));
    let other_version = sealer(2, 1, 1);
    assert!(matches!(
        other_version.open_secret(&binding("user-a", "dndbeyond"), &blob),
        Err(SealError::UnknownKeyVersion(1))
    ));
}

#[test]
fn debug_never_shows_the_plaintext() {
    let s = sealer(1, 1, 1);
    let b = binding("user-a", "dndbeyond");
    let secret = SecretString::from(COOKIE);
    let blob = s.seal_secret(&b, &secret).unwrap();
    let opened = s.open_secret(&b, &blob).unwrap();
    for shown in [
        format!("{secret:?}"),
        format!("{opened:?}"),
        format!("{s:?}"),
    ] {
        assert!(!shown.contains("cobalt"), "{shown}");
    }
}

#[test]
fn bytes_that_are_not_text_are_refused() {
    let s = sealer(1, 1, 1);
    let b = binding("user-a", "dndbeyond");
    let blob = s.seal(&b, &[0xff, 0xfe, b'x']).unwrap();
    let e = s.open_secret(&b, &blob).unwrap_err();
    assert!(matches!(e, SealError::Malformed(_)), "{e:?}");
}

#[test]
fn rewrap_keeps_the_text_and_changes_the_wrapped_key() {
    let b = binding("user-a", "dndbeyond");
    let blob_v1 = sealer(1, 1, 1)
        .seal_secret(&b, &SecretString::from(COOKIE))
        .unwrap();
    let ring = KeyRing::new(2, MasterKey::from_bytes([2; 32]))
        .with_retired(1, MasterKey::from_bytes([1; 32]))
        .unwrap();
    let rotated = Sealer::builder(ring)
        .random(Arc::new(FakeRandom::from_seed(2)))
        .build();
    let blob_v2 = rotated.rewrap(&b, &blob_v1).unwrap();
    assert_eq!(Sealer::key_version(&blob_v2).unwrap(), 2);
    // The header (version, wrap nonce, wrapped data key) changed; the payload did not.
    let header = mbr_seal::HEADER_LEN;
    assert_ne!(blob_v1[..header], blob_v2[..header]);
    assert_eq!(blob_v1[header..], blob_v2[header..]);
    let v2_only = sealer(2, 2, 3);
    assert_eq!(
        v2_only.open_secret(&b, &blob_v2).unwrap().expose_secret(),
        COOKIE
    );
}

#[test]
fn unknown_formats_are_refused() {
    let s = sealer(1, 1, 1);
    let b = binding("user-a", "dndbeyond");
    let mut blob = s.seal_secret(&b, &SecretString::from(COOKIE)).unwrap();
    blob[2] = b'9'; // "MS9"
    assert!(matches!(
        s.open_secret(&b, &blob),
        Err(SealError::Malformed(_))
    ));
    assert!(matches!(
        s.open_secret(&b, b"v1:abc:def"),
        Err(SealError::Malformed(_))
    ));
}

#[test]
fn hints_show_at_most_four_and_never_more_than_a_quarter() {
    let hint = |s: &str| masked_hint(&SecretString::from(s));
    assert_eq!(hint(""), "");
    assert_eq!(hint("abc"), "••••");
    assert_eq!(hint("abcd"), "••••d");
    assert_eq!(hint("abcdefgh"), "••••gh");
    assert_eq!(hint("abcdefghijklmnop"), "••••mnop");
    assert_eq!(hint(COOKIE), "••••7f3a");
    // Characters, not bytes: never splits a character.
    assert_eq!(hint("ééééééééé🔑🔑🔑🔑"), "••••🔑🔑🔑"); // 13 characters: 3 shown
}
