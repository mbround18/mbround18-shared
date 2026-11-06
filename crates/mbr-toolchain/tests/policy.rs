//! T009: every policy row against the 2026-11-06 fixtures.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{TODAY, eol};
use mbr_toolchain::{Detected, Policy, Status, Tool, judge};
use time::macros::date;

fn status(tool: Tool, version: &str, product: &str) -> Status {
    judge(
        &Detected::with_version(tool, version.parse().unwrap()),
        &eol(product),
        Policy::for_tool(tool, 3),
        TODAY,
    )
}

#[test]
fn node() {
    let s = status(Tool::Node, "26.13.0", "nodejs");
    assert!(matches!(s, Status::Supported { .. }));
    assert_eq!(s.to_string(), "ok (LTS, active until 2027-10-27)");

    let s = status(Tool::Node, "24.22.2", "nodejs");
    assert_eq!(
        s,
        Status::Maintenance {
            until: date!(2028 - 04 - 30)
        }
    );
    assert_eq!(s.to_string(), "ok (LTS maintenance until 2028-04-30)");
    assert!(!s.is_warning());

    let s = status(Tool::Node, "25.9.0", "nodejs");
    assert!(
        matches!(s, Status::EndOfLife { since, .. } if since == date!(2026 - 06 - 01)),
        "EOL wins over not-LTS"
    );

    let s = status(Tool::Node, "20.19.0", "nodejs");
    assert_eq!(s.to_string(), "node 20 reached end of life on 2026-04-30");
    assert!(s.is_warning());

    // Before 25 reached end of life, it is a non-LTS line.
    let s = judge(
        &Detected::with_version(Tool::Node, "25.1.0".parse().unwrap()),
        &eol("nodejs"),
        Policy::for_tool(Tool::Node, 3),
        date!(2026 - 03 - 01),
    );
    assert!(matches!(s, Status::NotLts { .. }), "{s:?}");
    assert_eq!(
        s.to_string(),
        "node 25 is not an LTS line; newest LTS is 24"
    );
}

#[test]
fn rust_counts_minors_behind() {
    assert_eq!(
        status(Tool::Rustc, "1.99.1", "rust").to_string(),
        "ok (latest stable)"
    );
    assert!(matches!(
        status(Tool::Rustc, "1.97.0", "rust"),
        Status::Supported { .. }
    ));
    let s = status(Tool::Rustc, "1.96.0", "rust");
    assert!(matches!(s, Status::Behind { releases: 3, .. }), "{s:?}");
    assert_eq!(
        s.to_string(),
        "rust 1.96 is 3 releases behind stable 1.99; Rust supports only the latest stable"
    );
    let lenient = judge(
        &Detected::with_version(Tool::Rustc, "1.96.0".parse().unwrap()),
        &eol("rust"),
        Policy::for_tool(Tool::Rustc, 5),
        TODAY,
    );
    assert!(matches!(lenient, Status::Supported { .. }), "{lenient:?}");
}

#[test]
fn latest_major_and_eol_tools() {
    assert!(matches!(
        status(Tool::Pnpm, "12.4.2", "pnpm"),
        Status::Supported { .. }
    ));
    let s = status(Tool::Pnpm, "11.2.0", "pnpm");
    assert_eq!(s.to_string(), "pnpm 11 is 1 major release behind latest 12");
    assert!(matches!(
        status(Tool::Psql, "13.20", "postgresql"),
        Status::EndOfLife { .. }
    ));
    assert!(matches!(
        status(Tool::Psql, "18.1", "postgresql"),
        Status::Supported { .. }
    ));
    assert!(matches!(
        status(Tool::Kubectl, "1.34.1", "kubernetes"),
        Status::EndOfLife { .. }
    ));
    assert!(matches!(
        status(Tool::Docker, "29.0.1", "docker-engine"),
        Status::Supported { .. }
    ));
}

#[test]
fn unknown_and_missing() {
    let s = status(Tool::Node, "99.0.0", "nodejs");
    assert_eq!(s.to_string(), "unknown (no release data for line 99)");
    assert!(!s.is_warning());

    let missing = |tool| {
        judge(
            &Detected::missing(tool),
            &eol("kubernetes"),
            Policy::for_tool(tool, 3),
            TODAY,
        )
    };
    let s = missing(Tool::Kustomize);
    assert!(
        s.to_string().starts_with("missing (optional, used by "),
        "{s}"
    );
    assert!(!s.is_warning());
    let s = missing(Tool::Rustc);
    assert!(
        s.to_string().starts_with("missing (required); install: "),
        "{s}"
    );
    assert!(s.is_warning());
}
