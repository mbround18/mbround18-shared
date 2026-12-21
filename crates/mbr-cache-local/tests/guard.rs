//! US2: a value read before a forget or clear of its key is never stored (036 T006, SC-002).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use mbr_cache_local::{Filled, LocalCache};
use mbr_testkit::FakeClock;

fn cache(clock: &FakeClock) -> Arc<LocalCache<str, u32>> {
    LocalCache::builder("guard")
        .ttl(Duration::from_secs(60))
        .max_entries(100)
        .max_load_time(Duration::from_secs(30))
        .clock(clock.clone())
        .build()
        .unwrap()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Ticket,
    ForgetA,
    ForgetB,
    Clear,
    Fill,
}

fn permutations(ops: &[Op]) -> Vec<Vec<Op>> {
    if ops.len() <= 1 {
        return vec![ops.to_vec()];
    }
    let mut out = Vec::new();
    for i in 0..ops.len() {
        let mut rest = ops.to_vec();
        let first = rest.remove(i);
        for mut tail in permutations(&rest) {
            tail.insert(0, first);
            out.push(tail);
        }
    }
    out
}

/// Every order of ticket, forget A, forget B, clear and fill (fill after ticket): the value is
/// stored only when nothing that ends A came between the ticket and the fill.
#[tokio::test]
async fn every_order_of_ticket_forget_clear_and_fill() {
    let mut checked = 0;
    for order in permutations(&[Op::Ticket, Op::ForgetA, Op::ForgetB, Op::Clear, Op::Fill]) {
        let t = order.iter().position(|&o| o == Op::Ticket).unwrap();
        let f = order.iter().position(|&o| o == Op::Fill).unwrap();
        if f < t {
            continue;
        }
        let clock = FakeClock::epoch();
        let cache = cache(&clock);
        let mut ticket = None;
        let mut filled = None;
        for op in &order {
            match op {
                Op::Ticket => ticket = Some(cache.ticket("a")),
                Op::ForgetA => cache.forget("a").await.unwrap(),
                Op::ForgetB => cache.forget("b").await.unwrap(),
                Op::Clear => cache.clear(),
                Op::Fill => filled = Some(cache.fill(ticket.take().unwrap(), 1)),
            }
        }
        let ended_a_between = order[t..f]
            .iter()
            .any(|o| matches!(o, Op::ForgetA | Op::Clear));
        let expected = if ended_a_between {
            Filled::Refused
        } else {
            Filled::Stored
        };
        assert_eq!(filled, Some(expected), "{order:?}");
        let ended_a_after = order[f..]
            .iter()
            .any(|o| matches!(o, Op::ForgetA | Op::Clear));
        let held = expected == Filled::Stored && !ended_a_after;
        assert_eq!(cache.get("a").is_some(), held, "{order:?}");
        checked += 1;
    }
    assert_eq!(checked, 60);
}

#[tokio::test]
async fn a_ticket_after_the_forget_is_stored() {
    let clock = FakeClock::epoch();
    let cache = cache(&clock);
    cache.forget("a").await.unwrap();
    let ticket = cache.ticket("a");
    assert_eq!(cache.fill(ticket, 1), Filled::Stored);
    assert_eq!(cache.get("a"), Some(1));
}

#[test]
fn a_ticket_older_than_max_load_time_is_refused() {
    let clock = FakeClock::epoch();
    let cache = cache(&clock);
    let ticket = cache.ticket("a");
    clock.advance(Duration::from_secs(30));
    assert_eq!(cache.fill(ticket, 1), Filled::Refused);
    assert_eq!(cache.metrics().refused_fills(), 1);
}

#[tokio::test]
async fn forget_records_are_pruned_without_letting_a_stale_fill_through() {
    let clock = FakeClock::epoch();
    let cache = cache(&clock);
    let early = cache.ticket("a");
    cache.forget("a").await.unwrap();
    clock.advance(Duration::from_secs(31));
    // A later forget prunes the old record; the early ticket is refused for its age.
    cache.forget("other").await.unwrap();
    assert_eq!(cache.fill(early, 1), Filled::Refused);
    let fresh = cache.ticket("a");
    assert_eq!(cache.fill(fresh, 2), Filled::Stored);
}

#[tokio::test]
async fn get_or_load_refuses_a_load_overtaken_by_a_forget() {
    let clock = FakeClock::epoch();
    let cache = cache(&clock);

    let v = cache
        .get_or_load("a", || async { Ok::<_, ()>(1) })
        .await
        .unwrap();
    assert_eq!((v, cache.get("a")), (1, Some(1)));

    cache.forget("a").await.unwrap();
    let during = Arc::clone(&cache);
    let v = cache
        .get_or_load("a", || async move {
            // The revoke lands while the database read is in flight.
            during.forget("a").await.unwrap();
            Ok::<_, ()>(2)
        })
        .await
        .unwrap();
    assert_eq!(v, 2, "the caller still gets what it read");
    assert_eq!(cache.get("a"), None, "but it is not cached");

    let err = cache
        .get_or_load("a", || async { Err::<u32, _>("db down") })
        .await;
    assert_eq!(err, Err("db down"));
    assert_eq!(cache.get("a"), None);
}
