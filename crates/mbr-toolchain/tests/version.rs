//! T004: loose version parsing, ordering and line names.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_toolchain::{LineShape, Version};

fn v(s: &str) -> Option<String> {
    Version::parse_loose(s).map(|v| v.to_string())
}

#[test]
fn parses_tool_output() {
    let cases = [
        ("v26.13.0", "26.13.0"),
        ("rustc 1.99.1 (58cf8f9c3 2026-10-13)", "1.99.1"),
        ("cargo 1.99.1 (abc 2026-10-01)", "1.99.1"),
        ("12.4.2", "12.4.2"),
        ("Docker version 29.0.1, build abc", "29.0.1"),
        ("psql (PostgreSQL) 18.1 (Ubuntu 18.1-1)", "18.1"),
        (
            "Client Version: v1.37.2\nKustomize Version: v5.7.1",
            "1.37.2",
        ),
        ("v5.7.1", "5.7.1"),
        ("sops 3.11.0 (latest)", "3.11.0"),
    ];
    for (input, want) in cases {
        assert_eq!(v(input).as_deref(), Some(want), "{input}");
    }
    assert_eq!(v("garbage"), None);
}

#[test]
fn orders_and_names_lines() {
    let a: Version = "1.99".parse().unwrap();
    let b: Version = "1.99.1".parse().unwrap();
    let c: Version = "1.100.0".parse().unwrap();
    assert!(a < b && b < c);
    let node: Version = "26.13.0".parse().unwrap();
    assert_eq!(node.line(LineShape::Major), "26");
    assert_eq!(b.line(LineShape::MajorMinor), "1.99");
}
