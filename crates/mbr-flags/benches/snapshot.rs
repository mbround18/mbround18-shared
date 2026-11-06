//! SC-004: `FlagStore::snapshot()` cost. `cargo bench -p mbr-flags`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::hint::black_box;
use std::time::Instant;

use mbr_flags::{FlagStore, MemSource, impl_flags};
use serde::{Deserialize, Serialize};

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct BenchFlags {
    on: bool,
    n: i64,
}
impl_flags!(BenchFlags);

fn main() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let store = rt
        .block_on(
            FlagStore::<BenchFlags>::builder()
                .source(MemSource::new())
                .finish(),
        )
        .unwrap();
    let iters = 10_000_000_u32;
    let start = Instant::now();
    for _ in 0..iters {
        black_box(black_box(&store).snapshot().on);
    }
    let per = start.elapsed() / iters;
    println!("snapshot: {per:?} per call over {iters} calls");
}
