//! US3: the feed's counters as OpenTelemetry instruments, labelled by feed name (035 T024).
//! One global meter provider per process, so this binary holds one test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::time::Duration;

use mbr_feed_core::{EventSink, Feed, MemRow, MemSource, Start};
use opentelemetry_sdk::metrics::data::{AggregatedMetrics, MetricData};
use opentelemetry_sdk::metrics::{InMemoryMetricExporter, PeriodicReader, SdkMeterProvider};

struct Count;

impl EventSink for Count {
    type Row = MemRow;
    fn publish(&self, _row: MemRow) -> usize {
        1
    }
}

#[tokio::test]
async fn feed_counters_are_exported_with_the_feed_label() {
    let exporter = InMemoryMetricExporter::default();
    let provider = SdkMeterProvider::builder()
        .with_reader(PeriodicReader::builder(exporter.clone()).build())
        .build();
    opentelemetry::global::set_meter_provider(provider.clone());

    let source = MemSource::new();
    source.push(MemRow {
        id: 1,
        at: source.now(),
        topic: 0,
    });
    source.push(MemRow {
        id: 2,
        at: source.now(),
        topic: 0,
    });
    source.fail_next("down");
    let feed = Feed::builder("otel_feed", source.clone(), Count)
        .start(Start::After(0))
        .poll_interval(Duration::from_millis(10))
        .wake_gap(Duration::from_millis(1))
        .spawn()
        .unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;

    provider.force_flush().unwrap();
    let batches = exporter.get_finished_metrics().unwrap();
    let mut seen = BTreeMap::new();
    for scope in batches.last().unwrap().scope_metrics() {
        for metric in scope.metrics() {
            let (value, labels) = match metric.data() {
                AggregatedMetrics::U64(MetricData::Sum(sum)) => {
                    let p = sum.data_points().next().unwrap();
                    (
                        i64::try_from(p.value()).unwrap(),
                        p.attributes()
                            .map(|kv| format!("{}={}", kv.key.as_str(), kv.value))
                            .collect::<Vec<_>>(),
                    )
                }
                AggregatedMetrics::I64(MetricData::Gauge(g)) => {
                    let p = g.data_points().next().unwrap();
                    (
                        p.value(),
                        p.attributes()
                            .map(|kv| format!("{}={}", kv.key.as_str(), kv.value))
                            .collect(),
                    )
                }
                _ => continue,
            };
            seen.insert(metric.name().to_owned(), (value, labels));
        }
    }
    assert_eq!(seen["mbr_feed.sent"].0, 2, "{seen:#?}");
    assert_eq!(seen["mbr_feed.errors"].0, 1);
    assert!(seen["mbr_feed.polls"].0 >= 2);
    assert!(seen.contains_key("mbr_feed.cursor"));
    assert!(
        seen.values().all(|(_, labels)| labels.len() == 1),
        "{seen:#?}"
    );
    feed.stop().await;
}
