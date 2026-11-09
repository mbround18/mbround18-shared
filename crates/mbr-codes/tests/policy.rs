//! T009: policy order and `decode: false` (FR-102, FR-110), plus re-reading (FR-109).
#![allow(clippy::unwrap_used, missing_docs)]

use mbr_codes::{Format, ReadPolicy, read_with, reread};

#[test]
fn listed_recognisers_run_first() {
    // A URL with `$` fields: SEMA declines (field 0 is not digits), so the URL recogniser wins...
    let raw = "https://x.test/1$2$3$4$5";
    assert_eq!(read_with(raw, &ReadPolicy::default()).format, Format::Url);
    // ...and a policy listing only SEMA still falls back to sniffing when SEMA declines.
    let sema_only = ReadPolicy {
        recognisers: vec![Format::Sema2026],
        decode: true,
    };
    assert_eq!(read_with(raw, &sema_only).format, Format::Url);
    let badge = "7$X$A$B$C";
    let url_first = ReadPolicy {
        recognisers: vec![Format::Url],
        decode: true,
    };
    assert_eq!(read_with(badge, &url_first).format, Format::Sema2026);
}

#[test]
fn decode_false_reads_nothing() {
    let policy = ReadPolicy {
        recognisers: vec![],
        decode: false,
    };
    let r = read_with("299987$AAIW1126$Michael$Bruno$Acme", &policy);
    assert_eq!(r.format, Format::Unknown);
    assert!(r.is_empty());
}

#[test]
fn reread_reads_every_raw() {
    let out = reread(["1$X$A$B$C", "nope"], &ReadPolicy::default());
    assert_eq!(
        out.iter().map(|r| r.format).collect::<Vec<_>>(),
        [Format::Sema2026, Format::Unknown]
    );
}

#[test]
fn policy_and_format_serde() {
    let p: ReadPolicy = serde_json::from_str(r#"{"recognisers":["sema2026"]}"#).unwrap();
    assert!(p.decode);
    assert_eq!(
        serde_json::to_string(&Format::Mecard).unwrap(),
        "\"mecard\""
    );
    assert_eq!(Format::Sema2026.as_str(), "sema2026");
}
