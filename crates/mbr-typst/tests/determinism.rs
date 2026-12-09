//! Determinism (SC-003) and the time cap.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assigning_clones)]

mod common;

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use common::{brand, content, options, sample, single, timestamp};
use mbr_typst::{Options, RenderError, render_pdf};
use serde_json::json;

#[test]
fn ten_renders_with_the_same_options_give_one_hash() {
    let hashes: BTreeSet<[u8; 32]> = (0..10)
        .map(|_| {
            render_pdf(&sample(), &brand(), "sample", &content(), &options())
                .unwrap()
                .sha256
        })
        .collect();
    assert_eq!(hashes.len(), 1);
}

#[test]
fn the_hash_is_the_sha256_of_the_pdf() {
    use sha2::{Digest, Sha256};
    let r = render_pdf(&sample(), &brand(), "sample", &content(), &options()).unwrap();
    let want: [u8; 32] = Sha256::digest(&r.pdf).into();
    assert_eq!(r.sha256, want);
}

#[test]
fn a_different_timestamp_gives_a_different_hash() {
    let a = render_pdf(&sample(), &brand(), "sample", &content(), &options()).unwrap();
    let mut later = options();
    later.timestamp = timestamp()
        .checked_add(jiff::SignedDuration::from_secs(1))
        .unwrap();
    let b = render_pdf(&sample(), &brand(), "sample", &content(), &later).unwrap();
    assert_ne!(a.sha256, b.sha256);
}

#[test]
fn an_endless_loop_ends_within_the_time_cap() {
    // `while true {}` is refused statically ("condition is always true").
    let t = single("#let i = 0\n#while i >= 0 { i += 1 }\nNever");
    let mut o = Options::at(timestamp());
    o.timeout = Some(Duration::from_secs(2));
    let start = Instant::now();
    let result = render_pdf(&t, &brand(), "doc", &json!({}), &o);
    let elapsed = start.elapsed();
    assert!(elapsed < Duration::from_secs(3), "took {elapsed:?}");
    match result {
        Err(RenderError::Timeout { limit }) => assert_eq!(limit, Duration::from_secs(2)),
        Err(RenderError::Template { message, .. }) => {
            assert!(
                message.contains("infinite") || message.contains("always true"),
                "{message}"
            );
        }
        other => panic!(
            "expected Timeout or a loop error, got {:?}",
            other.map(|r| r.pages)
        ),
    }
}

#[test]
fn a_slow_render_past_the_cap_is_a_timeout() {
    // Deep but finite work: far more than a millisecond in any build.
    let t = single("#let n = 0\n#for i in range(4000) { for j in range(4000) { n += 1 } }\n#n");
    let mut o = Options::at(timestamp());
    o.timeout = Some(Duration::from_millis(1));
    match render_pdf(&t, &brand(), "doc", &json!({}), &o) {
        Err(RenderError::Timeout { limit }) => assert_eq!(limit, Duration::from_millis(1)),
        other => panic!("expected Timeout, got {:?}", other.map(|r| r.pages)),
    }
}
