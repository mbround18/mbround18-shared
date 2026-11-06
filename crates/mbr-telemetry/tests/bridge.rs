//! `TextMetricsBridge` reports the registry's numbers through an `OTel` meter (research R11).
#![cfg(feature = "metrics-text")]
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::sync::Arc;

use mbr_metrics_text::{Buckets, Registry};
use mbr_telemetry::bridge::TextMetricsBridge;
use opentelemetry::metrics::MeterProvider as _;
use opentelemetry_sdk::metrics::data::{AggregatedMetrics, MetricData, ResourceMetrics};
use opentelemetry_sdk::metrics::{InMemoryMetricExporter, PeriodicReader, SdkMeterProvider};

/// `(metric name, sorted "k=v,..." attributes) -> value as f64`.
fn flatten(rm: &ResourceMetrics) -> BTreeMap<(String, String), f64> {
    let mut out = BTreeMap::new();
    for scope in rm.scope_metrics() {
        for metric in scope.metrics() {
            let name = metric.name().to_owned();
            let mut push = |attrs: Vec<String>, value: f64| {
                let mut attrs = attrs;
                attrs.sort();
                out.insert((name.clone(), attrs.join(",")), value);
            };
            match metric.data() {
                AggregatedMetrics::U64(MetricData::Sum(sum)) => {
                    for p in sum.data_points() {
                        let attrs = p
                            .attributes()
                            .map(|kv| format!("{}={}", kv.key.as_str(), kv.value))
                            .collect();
                        #[allow(clippy::cast_precision_loss)]
                        push(attrs, p.value() as f64);
                    }
                }
                AggregatedMetrics::F64(MetricData::Sum(sum)) => {
                    for p in sum.data_points() {
                        let attrs = p
                            .attributes()
                            .map(|kv| format!("{}={}", kv.key.as_str(), kv.value))
                            .collect();
                        push(attrs, p.value());
                    }
                }
                AggregatedMetrics::F64(MetricData::Gauge(gauge)) => {
                    for p in gauge.data_points() {
                        let attrs = p
                            .attributes()
                            .map(|kv| format!("{}={}", kv.key.as_str(), kv.value))
                            .collect();
                        push(attrs, p.value());
                    }
                }
                other => panic!("unexpected aggregation for {name}: {other:?}"),
            }
        }
    }
    out
}

#[test]
fn registry_families_reach_the_meter() {
    let registry = Arc::new(Registry::new());
    let requests = registry
        .counter(
            "http_requests_total",
            "HTTP requests",
            &[("method", &["GET", "POST"]), ("status", &["2xx", "5xx"])],
        )
        .unwrap();
    let inflight = registry.gauge("inflight", "In flight", &[]).unwrap();
    let latency = registry
        .histogram(
            "latency_seconds",
            "Latency",
            &[],
            Buckets::new(&[0.1, 1.0]).unwrap(),
        )
        .unwrap();

    let exporter = InMemoryMetricExporter::default();
    let provider = SdkMeterProvider::builder()
        .with_reader(PeriodicReader::builder(exporter.clone()).build())
        .build();
    let collect = || {
        provider.force_flush().unwrap();
        let mut batches = exporter.get_finished_metrics().unwrap();
        exporter.reset();
        batches.pop().unwrap()
    };
    let meter = provider.meter("bridge-test");
    let _bridge = TextMetricsBridge::register(&registry, &meter);

    for _ in 0..3 {
        requests.with(&["GET", "2xx"]).unwrap().inc();
    }
    requests.with(&["POST", "5xx"]).unwrap().inc();
    inflight.set(7);
    latency.observe(0.05);
    latency.observe(0.5);
    latency.observe(5.0);

    let flat = flatten(&collect());

    // Counters lose `_total`; attributes carry the labels.
    assert_eq!(
        flat[&(
            "http_requests".to_owned(),
            "method=GET,status=2xx".to_owned()
        )],
        3.0,
        "{flat:#?}"
    );
    assert_eq!(
        flat[&(
            "http_requests".to_owned(),
            "method=POST,status=5xx".to_owned()
        )],
        1.0
    );
    assert_eq!(flat[&("inflight".to_owned(), String::new())], 7.0);
    // Histogram as cumulative counters.
    assert_eq!(
        flat[&("latency_seconds_count".to_owned(), String::new())],
        3.0
    );
    assert!((flat[&("latency_seconds_sum".to_owned(), String::new())] - 5.55).abs() < 1e-9);
    assert_eq!(
        flat[&("latency_seconds_bucket".to_owned(), "le=0.1".to_owned())],
        1.0
    );
    assert_eq!(
        flat[&("latency_seconds_bucket".to_owned(), "le=1".to_owned())],
        2.0
    );
    assert_eq!(
        flat[&("latency_seconds_bucket".to_owned(), "le=+Inf".to_owned())],
        3.0
    );

    // A second collection sees the new value, not a double count.
    requests.with(&["GET", "2xx"]).unwrap().inc();
    assert_eq!(
        flatten(&collect())[&(
            "http_requests".to_owned(),
            "method=GET,status=2xx".to_owned()
        )],
        4.0
    );
    provider.shutdown().unwrap();
}
