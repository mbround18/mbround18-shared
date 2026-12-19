//! 023 T005/T007: `GpuLock` on a machine without a GPU, with fake releasers standing in for
//! generators' workers, and `LocalGenerator`'s lock and release paths without model weights.
#![cfg(feature = "local")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use mbr_imagegen::GenerateError;
use mbr_imagegen::local::parts::{GpuLock, GpuMember, Residency};
use tokio::sync::oneshot;

/// A fake generator: `loaded` is its models' presence; its releaser clears it and counts calls.
struct Fake {
    member: GpuMember,
    loaded: Arc<AtomicBool>,
    releases: Arc<AtomicUsize>,
}

fn fake(lock: &GpuLock) -> Fake {
    let loaded = Arc::new(AtomicBool::new(false));
    let releases = Arc::new(AtomicUsize::new(0));
    let (l, r) = (Arc::clone(&loaded), Arc::clone(&releases));
    let member = lock.join(move || {
        l.store(false, Ordering::SeqCst);
        r.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        let _ = tx.send(());
        Some(rx)
    });
    Fake {
        member,
        loaded,
        releases,
    }
}

impl Fake {
    /// Takes the lock and "loads" this generator's models, as a worker does before a job.
    async fn run(&self) -> Result<mbr_imagegen::local::parts::GpuGuard, GenerateError> {
        let guard = self.member.acquire().await?;
        self.loaded.store(true, Ordering::SeqCst);
        Ok(guard)
    }
}

#[tokio::test]
async fn a_held_lock_is_busy_without_a_wait() {
    let lock = GpuLock::new(Residency::Shared);
    let (a, b) = (fake(&lock), fake(&lock));
    let held = a.run().await.unwrap();
    assert_eq!(b.run().await.err(), Some(GenerateError::Busy));
    drop(held);
    assert!(b.run().await.is_ok());
}

#[tokio::test(start_paused = true)]
async fn a_bounded_wait_acquires_when_freed_and_is_busy_after_it() {
    let lock = GpuLock::new(Residency::Shared).with_wait(Duration::from_secs(2));
    let (a, b) = (fake(&lock), fake(&lock));
    let held = a.run().await.unwrap();
    let freer = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(1)).await;
        drop(held);
    });
    let started = tokio::time::Instant::now();
    let got = b.run().await.unwrap();
    assert_eq!(started.elapsed(), Duration::from_secs(1));
    freer.await.unwrap();

    let started = tokio::time::Instant::now();
    assert_eq!(a.run().await.err(), Some(GenerateError::Busy));
    assert_eq!(started.elapsed(), Duration::from_secs(2));
    drop(got);
}

#[tokio::test]
async fn the_guard_is_released_when_the_holder_panics() {
    let lock = GpuLock::new(Residency::Shared);
    let a = Arc::new(fake(&lock));
    let b = fake(&lock);
    let held = Arc::clone(&a);
    let panicked = tokio::spawn(async move {
        let _guard = held.run().await.unwrap();
        panic!("the holder fails mid-job");
    })
    .await;
    assert!(panicked.is_err());
    assert!(b.run().await.is_ok());
}

#[tokio::test]
async fn shared_residency_never_releases_anyone() {
    let lock = GpuLock::new(Residency::Shared);
    let (a, b) = (fake(&lock), fake(&lock));
    for _ in 0..3 {
        drop(a.run().await.unwrap());
        drop(b.run().await.unwrap());
    }
    assert_eq!(a.releases.load(Ordering::SeqCst), 0);
    assert_eq!(b.releases.load(Ordering::SeqCst), 0);
    assert!(a.loaded.load(Ordering::SeqCst) && b.loaded.load(Ordering::SeqCst));
}

#[tokio::test]
async fn exclusive_residency_releases_the_other_generator_before_handing_over() {
    let lock = GpuLock::new(Residency::Exclusive);
    let (a, b) = (fake(&lock), fake(&lock));
    drop(a.run().await.unwrap());
    assert_eq!(
        a.releases.load(Ordering::SeqCst),
        0,
        "nobody to release yet"
    );

    let g = b.member.acquire().await.unwrap();
    assert_eq!(a.releases.load(Ordering::SeqCst), 1);
    assert!(
        !a.loaded.load(Ordering::SeqCst),
        "released before B got the guard"
    );
    drop(g);

    drop(a.run().await.unwrap());
    assert_eq!(b.releases.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn the_resident_generator_taking_the_lock_again_releases_nobody() {
    let lock = GpuLock::new(Residency::Exclusive);
    let (a, b) = (fake(&lock), fake(&lock));
    for _ in 0..3 {
        drop(a.run().await.unwrap());
    }
    assert_eq!(a.releases.load(Ordering::SeqCst), 0);
    assert_eq!(b.releases.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_member_that_released_itself_is_not_released_again() {
    let lock = GpuLock::new(Residency::Exclusive);
    let (a, b) = (fake(&lock), fake(&lock));
    drop(a.run().await.unwrap());
    a.loaded.store(false, Ordering::SeqCst);
    a.member.released();
    drop(b.run().await.unwrap());
    assert_eq!(a.releases.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn exclusive_keeps_at_most_one_generator_loaded_over_random_interleavings() {
    let lock = GpuLock::new(Residency::Exclusive);
    let fakes = [fake(&lock), fake(&lock), fake(&lock)];
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    for _ in 0..1000 {
        // xorshift64: deterministic, no extra dependency.
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let pick = usize::try_from(state % 3).unwrap();
        let guard = fakes[pick].run().await.unwrap();
        let loaded = fakes
            .iter()
            .filter(|f| f.loaded.load(Ordering::SeqCst))
            .count();
        assert_eq!(
            loaded, 1,
            "exactly the holder is loaded while it holds the lock"
        );
        drop(guard);
    }
}
