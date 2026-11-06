//! Randomness behind a trait, with a seeded deterministic fake.

use std::sync::{Arc, Mutex};

use rand_chacha::ChaCha12Rng;
use rand_core::{Rng as _, SeedableRng as _};

/// A source of random bytes. Production code takes `impl RandomSource` or
/// `Arc<dyn RandomSource>` so tests can substitute [`FakeRandom`].
pub trait RandomSource: Send + Sync {
    /// Fill `dest` with random bytes.
    fn fill_bytes(&self, dest: &mut [u8]);
}

/// Typed helpers on top of [`RandomSource::fill_bytes`]; implemented for every source.
pub trait RandomSourceExt: RandomSource {
    /// A random `u64`.
    fn u64(&self) -> u64 {
        u64::from_le_bytes(self.bytes::<8>())
    }
    /// `N` random bytes.
    fn bytes<const N: usize>(&self) -> [u8; N] {
        let mut out = [0u8; N];
        self.fill_bytes(&mut out);
        out
    }
}

impl<R: RandomSource + ?Sized> RandomSourceExt for R {}

/// The operating system's random number generator.
///
/// # Panics
/// Panics if the OS RNG fails: there is no safe fallback for randomness, so a test (or a
/// service) must stop rather than continue with weak bytes.
#[derive(Debug, Clone, Copy, Default)]
pub struct OsRandom;

impl RandomSource for OsRandom {
    fn fill_bytes(&self, dest: &mut [u8]) {
        getrandom::fill(dest).expect("operating system random number generator failed");
    }
}

/// A deterministic `ChaCha12` stream seeded from a `u64`.
///
/// The same seed yields byte-identical output on every platform and in every run. Not `Clone`:
/// two handles over one stream would make ordering between them part of the test.
#[derive(Debug)]
pub struct FakeRandom(Mutex<ChaCha12Rng>);

impl FakeRandom {
    /// A source whose stream is fully determined by `seed`.
    #[must_use]
    pub fn from_seed(seed: u64) -> Self {
        Self(Mutex::new(ChaCha12Rng::seed_from_u64(seed)))
    }
}

impl RandomSource for FakeRandom {
    fn fill_bytes(&self, dest: &mut [u8]) {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .fill_bytes(dest);
    }
}

impl<R: RandomSource + ?Sized> RandomSource for &R {
    fn fill_bytes(&self, dest: &mut [u8]) {
        (**self).fill_bytes(dest);
    }
}

impl<R: RandomSource + ?Sized> RandomSource for Arc<R> {
    fn fill_bytes(&self, dest: &mut [u8]) {
        (**self).fill_bytes(dest);
    }
}

impl<R: RandomSource + ?Sized> RandomSource for Box<R> {
    fn fill_bytes(&self, dest: &mut [u8]) {
        (**self).fill_bytes(dest);
    }
}
