//! The proof-of-work and pass-through drivers, and the shared `verify`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_botcheck::{
    BotCheck, Challenge, MAX_BITS, MAX_NONCE_LEN, MIN_BITS, Off, Pow, SALT_BYTES, Verdict, verify,
};

/// The first nonce that meets `bits` for `salt`, and how many leading zero
/// bits it actually reaches. Small difficulties only, so the tests stay fast.
fn solve(salt: &[u8], bits: u8) -> (u64, u8) {
    let nonce = (0..=u64::MAX)
        .find(|n| verify(salt, bits, &n.to_string()))
        .unwrap();
    let mut reached = bits;
    while reached < 255 && verify(salt, reached + 1, &nonce.to_string()) {
        reached += 1;
    }
    (nonce, reached)
}

#[test]
fn accepts_a_correct_nonce_and_rejects_one_bit_short() {
    let salt = [7u8; SALT_BYTES];
    let (nonce, zeros) = solve(&salt, 10);
    assert!(verify(&salt, 10, &nonce.to_string()));
    // The same answer against one bit more than it reaches.
    assert!(!verify(&salt, zeros + 1, &nonce.to_string()));
}

#[test]
fn rejects_empty_long_and_non_decimal_nonces() {
    let salt = [1u8; SALT_BYTES];
    assert!(!verify(&salt, 0, ""));
    assert!(!verify(&salt, 0, &"1".repeat(MAX_NONCE_LEN + 1)));
    assert!(!verify(&salt, 0, "12a"));
    assert!(!verify(&salt, 0, "-1"));
    assert!(!verify(&salt, 0, " 1"));
    // Zero bits means any well-formed nonce passes: the shape check is what
    // refused the cases above.
    assert!(verify(&salt, 0, "1"));
    assert!(verify(&salt, 0, &"9".repeat(MAX_NONCE_LEN)));
}

#[test]
fn an_answer_for_another_salt_fails() {
    let a = [2u8; SALT_BYTES];
    let b = [3u8; SALT_BYTES];
    let (nonce, _) = solve(&a, 12);
    let pow = Pow::new(12).unwrap();
    let theirs = Challenge { salt: b, bits: 12 };
    // Fixed salts, so this is deterministic: the nonce that solves `a` does
    // not solve `b`.
    assert_eq!(
        pow.check(Some(&theirs), Some(&nonce.to_string())),
        Verdict::Failed
    );
}

#[test]
fn pow_verdicts() {
    let pow = Pow::new(MIN_BITS).unwrap();
    let c = pow.challenge().unwrap();
    assert_eq!(c.bits, MIN_BITS);
    let (nonce, _) = solve(&c.salt, c.bits);
    assert_eq!(
        pow.check(Some(&c), Some(&nonce.to_string())),
        Verdict::Passed
    );
    assert_eq!(pow.check(Some(&c), None), Verdict::Missing);
    assert_eq!(pow.check(None, None), Verdict::Missing);
    assert_eq!(pow.check(None, Some("1")), Verdict::Failed);
    assert_eq!(pow.check(Some(&c), Some("")), Verdict::Failed);
    assert_eq!(pow.name(), "pow");
    assert_eq!(pow.bits(), MIN_BITS);
}

#[test]
fn challenges_are_fresh() {
    let pow = Pow::new(18).unwrap();
    assert_ne!(pow.challenge().unwrap().salt, pow.challenge().unwrap().salt);
}

#[test]
fn difficulty_is_bounded() {
    assert!(Pow::new(MIN_BITS - 1).is_none());
    assert!(Pow::new(MAX_BITS + 1).is_none());
    assert!(Pow::new(MIN_BITS).is_some());
    assert!(Pow::new(MAX_BITS).is_some());
    assert!(Pow::new(18).is_some());
}

#[test]
fn off_passes_everything_and_issues_nothing() {
    assert_eq!(Off.challenge(), None);
    assert_eq!(Off.check(None, None), Verdict::Passed);
    assert_eq!(Off.check(None, Some("junk")), Verdict::Passed);
    assert_eq!(Off.name(), "off");
}

#[test]
fn salt_hex_is_lowercase_and_32_chars() {
    let c = Challenge {
        salt: [0xab; SALT_BYTES],
        bits: 8,
    };
    assert_eq!(c.salt_hex(), "ab".repeat(SALT_BYTES));
}

#[test]
fn verdict_labels_are_stable() {
    assert_eq!(Verdict::Passed.as_str(), "passed");
    assert_eq!(Verdict::Missing.as_str(), "missing");
    assert_eq!(Verdict::Failed.as_str(), "failed");
    assert_eq!(Verdict::Expired.as_str(), "expired");
    assert!(Verdict::Passed.is_passed());
    assert!(!Verdict::Expired.is_passed());
}
