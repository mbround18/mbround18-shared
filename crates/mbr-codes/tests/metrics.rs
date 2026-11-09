//! T014: `code_reads_total{format}`.
#![cfg(feature = "metrics")]
#![allow(clippy::unwrap_used, missing_docs)]

use mbr_codes::{CodeMetrics, read};
use mbr_metrics_text::Registry;

#[test]
fn counts_by_format() {
    let reg = Registry::new();
    let m = CodeMetrics::register(&reg).unwrap();
    m.observe(&read("1$X$A$B$C"));
    m.observe(&read("nope"));
    m.observe(&read("nope"));
    let text = reg.render();
    assert!(
        text.contains("code_reads_total{format=\"sema2026\"} 1"),
        "{text}"
    );
    assert!(
        text.contains("code_reads_total{format=\"unknown\"} 2"),
        "{text}"
    );
}
