//! T031 (simulation, SC-002 upload half): 1,000 seeded sequences of shuffled, duplicated,
//! dropped and corrupted chunks, store failures, restarts and repeated `start`/`complete`.
//! Every file must be stored exactly once with its original bytes.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::cast_possible_truncation,
    missing_docs
)]

mod support;

use std::path::Path;
use std::time::Duration;

use mbr_offline::{UploadState, crc32};
use mbr_resumable::{MemStore, ResumableError, Uploads};
use rand_chacha::ChaCha8Rng;
use rand_core::{Rng as _, SeedableRng as _};
use support::{MIB, chunk, file_bytes, req, settle};

const SEQUENCES: u64 = 1_000;

fn open(root: &Path, store: &MemStore) -> Uploads<MemStore> {
    Uploads::builder(root, store.clone())
        .store_attempts(3)
        .store_backoff(Duration::from_millis(10))
        .build()
        .unwrap()
}

fn below(rng: &mut ChaCha8Rng, n: u64) -> u64 {
    rng.next_u64() % n
}

#[tokio::test(start_paused = true)]
async fn every_file_is_stored_once_with_its_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let store = MemStore::new();
    let mut u = open(dir.path(), &store);
    for seed in 0..SEQUENCES {
        run(seed, dir.path(), &store, &mut u).await;
    }
}

async fn run(seed: u64, root: &Path, store: &MemStore, u: &mut Uploads<MemStore>) {
    let mut rng = ChaCha8Rng::seed_from_u64(seed);
    // Mostly small tails keep the disk traffic down; one in four is a near-full last chunk.
    let full = below(&mut rng, 3);
    let tail = if below(&mut rng, 4) == 0 {
        1 + below(&mut rng, MIB)
    } else {
        1 + below(&mut rng, 4096)
    };
    let size = full * MIB + tail;
    let file = file_bytes(size, seed as u8);
    let name = format!("f{seed}.bin");
    let key = format!("sema-2026/{name}");

    let s = u.start(req(&name, size)).await.unwrap();
    let id = s.id.clone();
    let chunks = s.chunks;
    let mut received = s.received;
    let crcs: Vec<u32> = (0..chunks).map(|n| crc32(chunk(&file, MIB, n))).collect();
    for step in 0.. {
        assert!(step < 2_000, "seed {seed}: no progress");
        match below(&mut rng, 100) {
            // A chunk: random order, duplicates allowed; a fifth of them never arrive.
            0..=59 => {
                let n = if received.len() < chunks as usize && below(&mut rng, 3) > 0 {
                    let missing: Vec<u32> = (0..chunks).filter(|n| !received.contains(n)).collect();
                    missing[below(&mut rng, missing.len() as u64) as usize]
                } else {
                    below(&mut rng, u64::from(chunks)) as u32
                };
                if below(&mut rng, 5) == 0 {
                    continue; // dropped on the way
                }
                let bytes = chunk(&file, MIB, n);
                if below(&mut rng, 10) == 0 {
                    let r = u
                        .put_chunk(&id, n, bytes, crcs[n as usize] ^ 0xdead_beef)
                        .await;
                    let state = u.status(&id).await.unwrap().state;
                    if matches!(state, UploadState::Receiving | UploadState::Failed) {
                        assert!(
                            matches!(r, Err(ResumableError::BadRequest(_))),
                            "seed {seed}: corrupt chunk accepted"
                        );
                    }
                    continue;
                }
                u.put_chunk(&id, n, bytes, crcs[n as usize]).await.unwrap();
                received = u.status(&id).await.unwrap().received;
            }
            // The client reloads (or another device picks it up): `start` finds the same upload.
            60..=69 => {
                let again = u.start(req(&name, size)).await.unwrap();
                assert_eq!(again.id, id, "seed {seed}");
                received = again.received;
            }
            // The server restarts over the same staging directory.
            70..=77 => {
                settle(u, &id).await;
                *u = open(root, store);
            }
            // The store becomes flaky for a while.
            78..=81 => store.fail_puts(below(&mut rng, 7) as u32),
            // Complete, possibly early, possibly twice.
            _ => match u.complete(&id).await {
                Err(ResumableError::BadRequest(msg)) => {
                    assert!(
                        received.len() < chunks as usize || msg.contains("missing"),
                        "seed {seed}: {msg}"
                    );
                }
                Err(e) => panic!("seed {seed}: {e}"),
                Ok(_) => {
                    let s = settle(u, &id).await;
                    if s.state == UploadState::Done {
                        break;
                    }
                    assert_eq!(s.state, UploadState::Failed, "seed {seed}");
                }
            },
        }
    }
    store.fail_puts(0);
    // Late traffic after `Done` changes nothing.
    let again = u.start(req(&name, size)).await.unwrap();
    assert_eq!(
        (again.state, again.skipped),
        (UploadState::Done, false),
        "seed {seed}"
    );
    u.complete(&id).await.unwrap();
    assert_eq!(
        store.get(&key).as_deref(),
        Some(file.as_slice()),
        "seed {seed}"
    );
    assert_eq!(store.puts(&key), 1, "seed {seed}: stored more than once");
}
