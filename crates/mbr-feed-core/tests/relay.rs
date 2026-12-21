//! US1: every committed row once, the cursor never past an unsettled id (035 T008).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::{Duration, SystemTime};

use mbr_feed_core::{Batch, Relay, RowStamp, Stamped};

#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    id: i64,
    at: u64,
}

impl Stamped for Row {
    fn stamp(&self) -> RowStamp {
        RowStamp {
            id: self.id,
            at: secs(self.at),
        }
    }
}

fn secs(s: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_000 + s)
}

fn batch(rows: &[(i64, u64)], now: u64) -> Batch<Row> {
    Batch {
        rows: rows.iter().map(|&(id, at)| Row { id, at }).collect(),
        now: secs(now),
    }
}

fn ids(rows: &[Row]) -> Vec<i64> {
    rows.iter().map(|r| r.id).collect()
}

const GRACE: Duration = Duration::from_secs(2);

#[test]
fn a_late_commit_inside_the_grace_is_delivered_once() {
    let mut relay = Relay::new(0);
    // 1 (old) and 3 (young) committed; 2 is still in flight.
    assert_eq!(
        ids(&relay.absorb(batch(&[(1, 0), (3, 2)], 3), GRACE)),
        [1, 3]
    );
    // 3 is young, so the cursor stops at 1, below the gap.
    assert_eq!(relay.cursor(), 1);
    // 2 commits; only 2 is new, and the cursor settles through it but not through 3.
    assert_eq!(ids(&relay.absorb(batch(&[(2, 1), (3, 2)], 3), GRACE)), [2]);
    assert_eq!(relay.cursor(), 2);
    // Once 3 is older than the grace, the cursor passes it and forgets it.
    assert_eq!(relay.absorb(batch(&[(3, 2)], 5), GRACE), Vec::<Row>::new());
    assert_eq!(relay.cursor(), 3);
    assert_eq!(relay.tracked(), 0);
}

#[test]
fn a_rolled_back_id_does_not_block_the_cursor() {
    let mut relay = Relay::new(0);
    assert_eq!(
        ids(&relay.absorb(batch(&[(1, 0), (3, 0)], 5), GRACE)),
        [1, 3]
    );
    assert_eq!(relay.cursor(), 3);
}

#[test]
fn repeated_reads_deliver_nothing_twice() {
    let mut relay = Relay::new(0);
    let rows = [(1, 10), (2, 10), (3, 10)];
    assert_eq!(relay.absorb(batch(&rows, 10), GRACE).len(), 3);
    for _ in 0..5 {
        assert_eq!(relay.absorb(batch(&rows, 10), GRACE), Vec::<Row>::new());
    }
    assert_eq!(relay.cursor(), 0);
    assert_eq!(relay.tracked(), 3);
}

#[test]
fn rows_at_or_below_the_cursor_are_never_returned() {
    let mut relay = Relay::new(5);
    assert_eq!(
        ids(&relay.absorb(batch(&[(4, 0), (5, 0), (6, 0)], 0), GRACE)),
        [6]
    );
}

#[test]
fn the_cursor_never_decreases_and_tracks_only_above_it() {
    let mut relay = Relay::new(0);
    let mut last = 0;
    for now in 0..20u64 {
        let rows: Vec<(i64, u64)> = (1..=i64::try_from(now).unwrap())
            .map(|id| (id, id.unsigned_abs()))
            .collect();
        relay.absorb(batch(&rows, now), GRACE);
        assert!(relay.cursor() >= last);
        last = relay.cursor();
    }
    assert_eq!(relay.cursor(), 17);
    assert_eq!(relay.tracked(), 2);
}

/// Ids 1..=5 are taken at t = id; each commits `delay` (0..=2) steps later, or never. The
/// grace (3) exceeds every transaction. Reading every step, every committed row must arrive
/// exactly once and nothing else.
#[test]
fn every_commit_order_delivers_each_row_once() {
    let grace = Duration::from_secs(3);
    // 0..=2 is a commit delay; 3 means rolled back.
    let mut checked = 0;
    for code in 0..4u32.pow(5) {
        let delays: Vec<u32> = (0..5).map(|i| (code / 4u32.pow(i)) % 4).collect();
        let committed = |id: i64, t: u64| {
            let d = delays[usize::try_from(id - 1).unwrap()];
            d < 3 && id.unsigned_abs() + u64::from(d) <= t
        };
        let mut relay = Relay::new(0);
        let mut delivered = Vec::new();
        for t in 0..15u64 {
            let rows: Vec<(i64, u64)> = (1..=5)
                .filter(|&id| id > relay.cursor() && committed(id, t))
                .map(|id| (id, id.unsigned_abs()))
                .collect();
            delivered.extend(ids(&relay.absorb(batch(&rows, t), grace)));
        }
        let expected: Vec<i64> = (1..=5)
            .filter(|&id| delays[usize::try_from(id - 1).unwrap()] < 3)
            .collect();
        delivered.sort_unstable();
        assert_eq!(delivered, expected, "delays {delays:?}");
        assert_eq!(relay.tracked(), 0, "delays {delays:?}");
        checked += 1;
    }
    assert_eq!(checked, 1024);
}

#[test]
fn a_later_page_delivers_without_moving_the_cursor() {
    let mut relay = Relay::new(0);
    // Page one: 1 old, 2 young, so the cursor stops at 1.
    assert_eq!(
        ids(&relay.absorb(batch(&[(1, 0), (2, 9)], 10), GRACE)),
        [1, 2]
    );
    // Page two is beyond 2: old rows there must not move the cursor past the young 2.
    assert_eq!(
        ids(&relay.absorb_beyond(batch(&[(3, 0), (4, 0)], 10))),
        [3, 4]
    );
    assert_eq!(relay.cursor(), 1);
    assert_eq!(
        relay.absorb_beyond(batch(&[(3, 0), (4, 0)], 10)),
        Vec::<Row>::new()
    );
}
