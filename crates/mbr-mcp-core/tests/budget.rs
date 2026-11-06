//! Contract `budget.md`.

use mbr_mcp_core::budget::{Budget, MAX_MAX_BYTES};

#[test]
fn new_clamps_to_the_ceiling() {
    assert_eq!(Budget::new(10).limit(), 10);
    assert_eq!(Budget::new(MAX_MAX_BYTES + 1).limit(), MAX_MAX_BYTES);
}

#[test]
fn resolve_defaults_and_clamps() {
    assert_eq!(Budget::resolve(None, 40_000), 40_000);
    assert_eq!(Budget::resolve(Some(0), 40_000), 40_000);
    assert_eq!(Budget::resolve(Some(123), 40_000), 123);
    assert_eq!(Budget::resolve(Some(500_000), 40_000), MAX_MAX_BYTES);
}

#[test]
fn try_spend_is_all_or_nothing_and_counts_refusals() {
    let mut b = Budget::new(10);
    assert!(b.try_spend(6));
    assert!(!b.try_spend(5));
    assert_eq!((b.spent(), b.remaining(), b.skipped()), (6, 4, 1));
    assert!(b.try_spend_str("abcd"));
    assert!(b.is_exhausted());
    assert!(!b.try_spend_str("x"));
    assert_eq!(b.skipped(), 2);
    assert!(b.try_spend(0), "zero always fits");
}

#[test]
fn spend_always_counts_and_may_overshoot() {
    let mut b = Budget::new(3);
    b.spend(5);
    assert_eq!((b.spent(), b.remaining(), b.skipped()), (5, 0, 0));
    assert!(b.is_exhausted());
    b.spend(usize::MAX);
    assert_eq!(b.spent(), usize::MAX);
}

#[test]
fn footer_rows() {
    let mut b = Budget::new(1);
    assert_eq!(b.footer(), None);
    b.note_skipped();
    assert_eq!(
        b.footer().as_deref(),
        Some("[1 skipped: raise max_bytes or narrow the request]")
    );
    for _ in 0..6 {
        b.note_skipped();
    }
    assert_eq!(
        b.footer().as_deref(),
        Some("[7 skipped: raise max_bytes or narrow the request]")
    );
}
