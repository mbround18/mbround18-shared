//! Exposition format is byte-exact and deterministic (`contracts/metrics-text.md`).
#![allow(clippy::unwrap_used)]

use mbr_metrics_text::{Buckets, Registry};

fn populated() -> Registry {
    let registry = Registry::new();
    let requests = registry
        .counter(
            "http_requests_total",
            "HTTP requests",
            &[
                ("method", &["GET", "POST"]),
                ("status", &["2xx", "4xx", "5xx"]),
            ],
        )
        .unwrap();
    requests.with(&["POST", "5xx"]).unwrap().inc();
    requests.with(&["GET", "2xx"]).unwrap().add(41);
    requests.with(&["GET", "2xx"]).unwrap().inc();

    let inflight = registry
        .gauge("inflight_requests", "Requests being handled", &[])
        .unwrap();
    inflight.set(3);
    inflight.dec();

    let ratio = registry
        .gauge_f64("cache_hit_ratio", "Hits / lookups\nsecond line \\ ok", &[])
        .unwrap();
    ratio.set(0.75);

    let latency = registry
        .histogram(
            "http_request_duration_seconds",
            "Latency",
            &[("route", &["/users/{id}"])],
            Buckets::latency(),
        )
        .unwrap();
    let h = latency.with(&["/users/{id}"]).unwrap();
    h.observe(0.012);
    h.observe(0.3);
    registry
}

#[test]
fn render_matches_snapshot() {
    insta::assert_snapshot!(populated().render());
}

#[test]
fn render_into_matches_render() {
    let registry = populated();
    let mut out = String::new();
    registry.render_into(&mut out).unwrap();
    assert_eq!(out, registry.render());
    assert_eq!(
        registry.render(),
        registry.render(),
        "two renders are byte-identical"
    );
}

#[test]
fn empty_registry_renders_nothing() {
    assert_eq!(Registry::new().render(), "");
}

#[test]
fn snapshot_preserves_registration_order() {
    let names: Vec<_> = populated().snapshot().into_iter().map(|f| f.name).collect();
    assert_eq!(
        names,
        [
            "http_requests_total",
            "inflight_requests",
            "cache_hit_ratio",
            "http_request_duration_seconds"
        ]
    );
}
