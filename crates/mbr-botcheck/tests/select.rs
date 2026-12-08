//! Driver selection from `BOT_CHECK_PROVIDER` and `BOT_CHECK_BITS`. Tests
//! pass a lookup function instead of touching the process environment.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::HashMap;

use mbr_botcheck::{BotCheckError, DEFAULT_BITS, botcheck_from_lookup};

fn vars(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let map: HashMap<String, String> = pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    move |key| map.get(key).cloned()
}

#[test]
fn unset_means_pow_at_eighteen_bits() {
    assert_eq!(DEFAULT_BITS, 18);
    let check = botcheck_from_lookup(vars(&[])).unwrap();
    assert_eq!(check.name(), "pow");
    assert_eq!(check.challenge().unwrap().bits, 18);
}

#[test]
fn an_empty_provider_is_the_default() {
    let check = botcheck_from_lookup(vars(&[("BOT_CHECK_PROVIDER", " ")])).unwrap();
    assert_eq!(check.name(), "pow");
}

#[test]
fn pow_takes_its_bits() {
    let check = botcheck_from_lookup(vars(&[
        ("BOT_CHECK_PROVIDER", "pow"),
        ("BOT_CHECK_BITS", "12"),
    ]))
    .unwrap();
    assert_eq!(check.challenge().unwrap().bits, 12);
}

#[test]
fn bits_outside_the_range_or_not_a_number_are_errors() {
    for bits in ["7", "27", "0", "-1", "eighteen", "300"] {
        let err = botcheck_from_lookup(vars(&[("BOT_CHECK_BITS", bits)]))
            .err()
            .unwrap();
        assert!(
            matches!(err, BotCheckError::InvalidBits(_)),
            "{bits}: {err}"
        );
        assert!(err.to_string().contains("BOT_CHECK_BITS"), "{err}");
    }
    for bits in ["8", "26", " 20 "] {
        assert!(
            botcheck_from_lookup(vars(&[("BOT_CHECK_BITS", bits)])).is_ok(),
            "{bits}"
        );
    }
}

#[test]
fn an_unknown_provider_is_an_error() {
    for provider in ["hcaptcha", "POW", "none", "of"] {
        let err = botcheck_from_lookup(vars(&[("BOT_CHECK_PROVIDER", provider)]))
            .err()
            .unwrap();
        assert!(
            matches!(err, BotCheckError::UnknownProvider(_)),
            "{provider}: {err}"
        );
        assert!(err.to_string().contains("BOT_CHECK_PROVIDER"), "{err}");
    }
}

#[test]
fn off_passes_and_warns() {
    let mut check = None;
    let seen = common::capture(|| {
        check = Some(botcheck_from_lookup(vars(&[("BOT_CHECK_PROVIDER", "off")])).unwrap());
    });
    let check = check.unwrap();
    assert_eq!(check.name(), "off");
    assert!(check.challenge().is_none());
    assert!(seen.lines().any(|l| l.starts_with("event WARN")), "{seen}");
}

#[test]
fn off_ignores_the_bits() {
    let check = botcheck_from_lookup(vars(&[
        ("BOT_CHECK_PROVIDER", "off"),
        ("BOT_CHECK_BITS", "99"),
    ]))
    .unwrap();
    assert_eq!(check.name(), "off");
}
