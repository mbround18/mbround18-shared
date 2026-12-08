//! The challenge ledger: single use, expiry under a fake clock, eviction at
//! the cap, concurrent verifies, and what the `botcheck.verify` span carries.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::{Arc, Barrier};
use std::time::Duration;

use mbr_botcheck::{
    BotCheck, ChallengeId, ChallengeLedger, DEFAULT_CAPACITY, DEFAULT_TTL, MIN_BITS, Off, Pow,
    Verdict, verify,
};
use mbr_testkit::FakeClock;

fn solve(salt: &[u8], bits: u8) -> String {
    (0..=u64::MAX)
        .map(|n| n.to_string())
        .find(|n| verify(salt, bits, n))
        .unwrap()
}

fn pow() -> Arc<dyn BotCheck> {
    Arc::new(Pow::new(MIN_BITS).unwrap())
}

fn ledger(clock: &FakeClock) -> ChallengeLedger<FakeClock> {
    ChallengeLedger::with_clock(pow(), clock.clone())
}

#[test]
fn defaults_are_five_minutes_and_ten_thousand() {
    assert_eq!(DEFAULT_TTL, Duration::from_secs(300));
    assert_eq!(DEFAULT_CAPACITY, 10_000);
    let l = ChallengeLedger::new(pow());
    assert_eq!(l.ttl(), DEFAULT_TTL);
    assert_eq!(l.capacity(), DEFAULT_CAPACITY);
    assert!(l.is_empty());
}

#[test]
fn a_solved_challenge_passes_once() {
    let clock = FakeClock::epoch();
    let l = ledger(&clock);
    let (id, c) = l.issue().unwrap();
    assert_eq!(l.len(), 1);
    let nonce = solve(&c.salt, c.bits);
    assert_eq!(l.verify(Some(&id), Some(&nonce)), Verdict::Passed);
    assert!(l.is_empty());
    // Replay of the same id and answer.
    assert_eq!(l.verify(Some(&id), Some(&nonce)), Verdict::Failed);
}

#[test]
fn a_wrong_answer_still_spends_the_challenge() {
    let clock = FakeClock::epoch();
    let l = ledger(&clock);
    let (id, c) = l.issue().unwrap();
    let nonce = solve(&c.salt, c.bits);
    // A non-decimal answer always fails, whatever the salt.
    assert_eq!(l.verify(Some(&id), Some("x")), Verdict::Failed);
    assert_eq!(l.verify(Some(&id), Some(&nonce)), Verdict::Failed);
}

#[test]
fn a_missing_answer_is_missing_and_spends_the_challenge() {
    let clock = FakeClock::epoch();
    let l = ledger(&clock);
    let (id, _) = l.issue().unwrap();
    assert_eq!(l.verify(Some(&id), None), Verdict::Missing);
    assert!(l.is_empty());
}

#[test]
fn an_unknown_or_absent_id_fails() {
    let clock = FakeClock::epoch();
    let l = ledger(&clock);
    let stranger: ChallengeId = "00".repeat(16).parse().unwrap();
    assert_eq!(l.verify(Some(&stranger), Some("1")), Verdict::Failed);
    assert_eq!(l.verify(None, Some("1")), Verdict::Failed);
    assert_eq!(l.verify(None, None), Verdict::Missing);
}

#[test]
fn a_challenge_expires_after_the_ttl() {
    let clock = FakeClock::epoch();
    let l = ledger(&clock).with_ttl(Duration::from_secs(60));
    let (id, c) = l.issue().unwrap();
    let nonce = solve(&c.salt, c.bits);
    clock.advance(Duration::from_secs(61));
    assert_eq!(l.verify(Some(&id), Some(&nonce)), Verdict::Expired);
    // Expired entries are spent too.
    assert_eq!(l.verify(Some(&id), Some(&nonce)), Verdict::Failed);
}

#[test]
fn a_challenge_is_live_up_to_the_ttl() {
    let clock = FakeClock::epoch();
    let l = ledger(&clock);
    let (id, c) = l.issue().unwrap();
    let nonce = solve(&c.salt, c.bits);
    clock.advance(DEFAULT_TTL);
    assert_eq!(l.verify(Some(&id), Some(&nonce)), Verdict::Passed);
}

#[test]
fn expiry_wins_over_a_missing_answer() {
    let clock = FakeClock::epoch();
    let l = ledger(&clock);
    let (id, _) = l.issue().unwrap();
    clock.advance(DEFAULT_TTL + Duration::from_secs(1));
    assert_eq!(l.verify(Some(&id), None), Verdict::Expired);
}

#[test]
fn the_oldest_challenge_is_evicted_at_the_cap() {
    let clock = FakeClock::epoch();
    let l = ledger(&clock).with_capacity(3);
    let issued: Vec<_> = (0..4).map(|_| l.issue().unwrap()).collect();
    assert_eq!(l.len(), 3);
    let (first, c0) = &issued[0];
    assert_eq!(
        l.verify(Some(first), Some(&solve(&c0.salt, c0.bits))),
        Verdict::Failed
    );
    for (id, c) in &issued[1..] {
        assert_eq!(
            l.verify(Some(id), Some(&solve(&c.salt, c.bits))),
            Verdict::Passed
        );
    }
}

#[test]
fn verifying_frees_room_so_live_entries_are_not_evicted() {
    let clock = FakeClock::epoch();
    let l = ledger(&clock).with_capacity(2);
    let (a, ca) = l.issue().unwrap();
    let (b, _) = l.issue().unwrap();
    assert_eq!(l.verify(Some(&b), None), Verdict::Missing);
    let _ = l.issue().unwrap();
    assert_eq!(
        l.verify(Some(&a), Some(&solve(&ca.salt, ca.bits))),
        Verdict::Passed
    );
}

#[test]
fn a_zero_capacity_is_raised_to_one() {
    let clock = FakeClock::epoch();
    let l = ledger(&clock).with_capacity(0);
    assert_eq!(l.capacity(), 1);
    let (id, c) = l.issue().unwrap();
    assert_eq!(
        l.verify(Some(&id), Some(&solve(&c.salt, c.bits))),
        Verdict::Passed
    );
}

#[test]
fn concurrent_verifies_of_one_id_pass_exactly_once() {
    let clock = FakeClock::epoch();
    let l = ledger(&clock);
    let (id, c) = l.issue().unwrap();
    let nonce = solve(&c.salt, c.bits);
    let threads = 8;
    let barrier = Barrier::new(threads);
    let verdicts: Vec<Verdict> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    barrier.wait();
                    l.verify(Some(&id), Some(&nonce))
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    assert_eq!(
        verdicts.iter().filter(|v| **v == Verdict::Passed).count(),
        1
    );
    assert_eq!(
        verdicts.iter().filter(|v| **v == Verdict::Failed).count(),
        threads - 1
    );
}

#[test]
fn the_off_driver_issues_nothing_and_passes() {
    let l = ChallengeLedger::new(Arc::new(Off));
    assert!(l.issue().is_none());
    assert_eq!(l.verify(None, None), Verdict::Passed);
    assert_eq!(l.name(), "off");
}

#[test]
fn ids_round_trip_through_hex_and_reject_bad_input() {
    let clock = FakeClock::epoch();
    let l = ledger(&clock);
    let (id, _) = l.issue().unwrap();
    let hex = id.to_string();
    assert_eq!(hex.len(), 32);
    assert!(
        hex.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    );
    assert_eq!(hex.parse::<ChallengeId>().unwrap(), id);
    assert!("".parse::<ChallengeId>().is_err());
    assert!("zz".repeat(16).parse::<ChallengeId>().is_err());
    assert!("00".repeat(17).parse::<ChallengeId>().is_err());
    let (other, _) = l.issue().unwrap();
    assert_ne!(id, other);
}

#[test]
fn the_verify_span_carries_the_verdict_and_never_the_nonce() {
    let clock = FakeClock::epoch();
    let l = ledger(&clock);
    let (id, c) = l.issue().unwrap();
    let nonce = solve(&c.salt, c.bits);
    let seen = common::capture(|| {
        assert_eq!(l.verify(Some(&id), Some(&nonce)), Verdict::Passed);
    });
    assert!(seen.contains("span botcheck.verify"), "{seen}");
    assert!(seen.contains("verdict=passed"), "{seen}");
    assert!(seen.contains("provider=pow"), "{seen}");
    for line in seen.lines() {
        assert!(
            !line
                .split_whitespace()
                .any(|field| field.ends_with(&format!("={nonce}"))),
            "{line}"
        );
    }
    assert!(!seen.contains(&id.to_string()), "{seen}");
}
