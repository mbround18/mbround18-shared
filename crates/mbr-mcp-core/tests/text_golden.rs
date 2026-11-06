//! Contract `formatting.md` "Text helpers": every row.
#![allow(clippy::unwrap_used)]

use std::time::Duration;

use mbr_mcp_core::{
    Error,
    text::{compact_count, elide, human, parse_size, plural, short_duration},
};

#[test]
fn human_sizes() {
    for (bytes, want) in [
        (0, "0B"),
        (812, "812B"),
        (1536, "1.5K"),
        (9_600, "9.3K"),
        (1024 * 1024, "1M"),
        (1_288_490_188, "1.1G"),
        (42 * 1024 * 1024 * 1024, "42G"),
    ] {
        assert_eq!(human(bytes), want, "human({bytes})");
    }
}

#[test]
fn compact_counts() {
    for (n, want) in [
        (0, "0"),
        (999, "999"),
        (8_600, "8.6k"),
        (12_400, "12k"),
        (1_500_000, "1500k"),
    ] {
        assert_eq!(compact_count(n), want, "compact_count({n})");
    }
}

#[test]
fn plurals() {
    assert_eq!(plural(1, "container"), "1 container");
    assert_eq!(plural(0, "container"), "0 containers");
}

#[test]
fn short_durations() {
    for (secs, want) in [(9, "9s"), (182, "3m"), (5 * 3600, "5h"), (9 * 86_400, "9d")] {
        assert_eq!(short_duration(Duration::from_secs(secs)), want);
    }
}

#[test]
fn elision() {
    assert_eq!(elide("a\nb", 10), "a b");
    assert_eq!(elide("abcdefghij", 5), "abcd…");
    assert_eq!(elide("abcd", 4), "abcd");
}

#[test]
fn sizes_parse_back() {
    assert_eq!(parse_size("0B").unwrap(), 0);
    assert_eq!(parse_size("41.2MB").unwrap(), 43_201_331);
    assert_eq!(parse_size("1.23GB").unwrap(), 1_320_702_443);
    for bad in ["N/A", ""] {
        let err = parse_size(bad).unwrap_err();
        assert!(
            matches!(err, Error::ParseSize { ref input } if input == bad),
            "{err:?}"
        );
        assert_eq!(err.to_string(), format!("cannot parse `{bad}` as a size"));
    }
}
