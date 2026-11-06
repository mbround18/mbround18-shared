//! Contract tests for `RandomSource` (`contracts/testkit-api.md`).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use mbr_testkit::{FakeRandom, OsRandom, RandomSource, RandomSourceExt as _};

#[test]
fn same_seed_same_bytes() {
    let mut first = [0u8; 64];
    let mut second = [0u8; 64];
    FakeRandom::from_seed(7).fill_bytes(&mut first);
    FakeRandom::from_seed(7).fill_bytes(&mut second);
    assert_eq!(first, second);
    let mut other = [0u8; 64];
    FakeRandom::from_seed(8).fill_bytes(&mut other);
    assert_ne!(first, other);
}

#[test]
fn seed_7_is_stable_across_runs() {
    // Pinned so a rand_chacha upgrade that changes the stream is caught here, not in a
    // downstream test that hard-coded a token.
    let mut first = [0u8; 8];
    FakeRandom::from_seed(7).fill_bytes(&mut first);
    assert_eq!(first, SEED_7_FIRST_8);
}
const SEED_7_FIRST_8: [u8; 8] = [190, 251, 168, 106, 233, 224, 194, 7];

#[test]
fn ext_helpers() {
    let source = FakeRandom::from_seed(1);
    let first = source.u64();
    let second = source.u64();
    assert_ne!(first, second, "stream advances");
    let bytes: [u8; 16] = source.bytes();
    assert_ne!(bytes, [0u8; 16]);
    let shared: Arc<dyn RandomSource> = Arc::new(FakeRandom::from_seed(1));
    assert_eq!(shared.u64(), FakeRandom::from_seed(1).u64());
}

#[test]
fn os_random_fills() {
    let mut buf = [0u8; 32];
    OsRandom.fill_bytes(&mut buf);
    assert_ne!(buf, [0u8; 32]);
    assert_ne!(OsRandom.u64(), OsRandom.u64());
}
