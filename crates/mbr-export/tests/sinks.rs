//! T040: `Sinks::dispatch` calls each enabled sink once, skips disabled ones, and reports a
//! failing sink without failing the others.
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::unwrap_used, missing_docs)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use mbr_export::{Delivery, DeliveryOutcome, ExportSink, FailingSink, MemSink, Sinks};

#[derive(Debug, Clone, PartialEq, Eq)]
struct Rec(u32);

fn d(sink: &str, outcome: DeliveryOutcome) -> Delivery {
    Delivery {
        sink: sink.into(),
        outcome,
    }
}

#[tokio::test]
async fn each_enabled_sink_is_called_once_and_disabled_ones_are_skipped() {
    let a = MemSink::new("a");
    let b = MemSink::new("b");
    let off = MemSink::new("off");
    let sinks = Sinks::new(|name: &str| name != "off")
        .add(a.clone())
        .add(b.clone())
        .add(off.clone());
    assert_eq!(sinks.names(), ["a", "b", "off"]);

    let out = sinks.dispatch(&Rec(1)).await;
    assert_eq!(
        out,
        [
            d("a", DeliveryOutcome::Delivered),
            d("b", DeliveryOutcome::Delivered),
            d("off", DeliveryOutcome::Skipped),
        ]
    );
    sinks.dispatch(&Rec(2)).await;
    assert_eq!(a.delivered(), [Rec(1), Rec(2)]);
    assert_eq!(b.delivered(), [Rec(1), Rec(2)]);
    assert_eq!(off.delivered(), Vec::<Rec>::new());
}

#[tokio::test]
async fn a_failing_sink_is_reported_and_the_others_still_deliver() {
    let failing = FailingSink::new("crm", "503 from upstream");
    let after = MemSink::new("after");
    let sinks = Sinks::new(|_: &str| true)
        .add(failing.clone())
        .add(after.clone());
    let out = sinks.dispatch(&Rec(7)).await;
    assert_eq!(out[0].sink, "crm");
    assert!(
        matches!(&out[0].outcome, DeliveryOutcome::Failed(m) if m.contains("503 from upstream")),
        "{out:?}"
    );
    assert!(!out[0].is_ok());
    assert_eq!(out[1], d("after", DeliveryOutcome::Delivered));
    assert!(out[1].is_ok());
    assert_eq!(failing.calls(), 1);
    assert_eq!(after.delivered(), [Rec(7)]);
}

#[tokio::test]
async fn the_enabled_predicate_is_read_on_every_dispatch() {
    let flag = Arc::new(AtomicBool::new(false));
    let seen = flag.clone();
    let sink = MemSink::new("hubspot");
    let sinks = Sinks::new(move |_: &str| seen.load(Ordering::SeqCst)).add(sink.clone());
    assert_eq!(
        sinks.dispatch(&Rec(1)).await,
        [d("hubspot", DeliveryOutcome::Skipped)]
    );
    flag.store(true, Ordering::SeqCst);
    assert_eq!(
        sinks.dispatch(&Rec(2)).await,
        [d("hubspot", DeliveryOutcome::Delivered)]
    );
    assert_eq!(sink.delivered(), [Rec(2)]);
}

#[tokio::test]
async fn no_sinks_means_no_deliveries_and_shared_sinks_work() {
    let sinks: Sinks<Rec> = Sinks::new(|_: &str| true);
    assert_eq!(sinks.dispatch(&Rec(1)).await, Vec::<Delivery>::new());

    let shared = Arc::new(MemSink::new("shared"));
    assert_eq!(ExportSink::<Rec>::name(&shared), "shared");
    let sinks = Sinks::new(|_: &str| true).add(shared.clone());
    sinks.dispatch(&Rec(3)).await;
    assert_eq!(shared.delivered(), [Rec(3)]);
}

#[test]
fn delivery_serialises_for_status_pages() {
    let json = serde_json::to_value([
        d("a", DeliveryOutcome::Delivered),
        d("b", DeliveryOutcome::Skipped),
        d("c", DeliveryOutcome::Failed("down".into())),
    ])
    .unwrap();
    assert_eq!(
        json,
        serde_json::json!([
            { "sink": "a", "outcome": "delivered" },
            { "sink": "b", "outcome": "skipped" },
            { "sink": "c", "outcome": { "failed": "down" } },
        ])
    );
}
