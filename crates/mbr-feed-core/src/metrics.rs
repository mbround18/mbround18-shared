//! Liveness counters. Read them to tell a stalled feed from an idle one: `polls` rising with
//! `sent` flat is an idle table; `polls` flat is a stalled loop; `started` false is a feed still
//! waiting for its source.

use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering::Relaxed};
use std::time::Duration;

use tokio::time::Instant;

/// One feed's counters. Every counter only grows.
#[derive(Debug)]
pub struct FeedMetrics {
    pub(crate) polls: AtomicU64,
    pub(crate) sent: AtomicU64,
    pub(crate) dropped: AtomicU64,
    pub(crate) errors: AtomicU64,
    pub(crate) panics: AtomicU64,
    pub(crate) timeouts: AtomicU64,
    pub(crate) wakes: AtomicU64,
    pub(crate) cursor: AtomicI64,
    pub(crate) started: AtomicBool,
    epoch: Instant,
    last_poll_ms: AtomicU64,
}

impl FeedMetrics {
    pub(crate) fn new() -> Self {
        Self {
            polls: AtomicU64::new(0),
            sent: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
            errors: AtomicU64::new(0),
            panics: AtomicU64::new(0),
            timeouts: AtomicU64::new(0),
            wakes: AtomicU64::new(0),
            cursor: AtomicI64::new(0),
            started: AtomicBool::new(false),
            epoch: Instant::now(),
            last_poll_ms: AtomicU64::new(0),
        }
    }

    /// Polls finished, whatever their outcome.
    pub fn polls(&self) -> u64 {
        self.polls.load(Relaxed)
    }
    /// Rows that reached at least one receiver.
    pub fn sent(&self) -> u64 {
        self.sent.load(Relaxed)
    }
    /// Rows that reached no receiver.
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Relaxed)
    }
    /// Reads the source reported as failed.
    pub fn errors(&self) -> u64 {
        self.errors.load(Relaxed)
    }
    /// Reads that panicked.
    pub fn panics(&self) -> u64 {
        self.panics.load(Relaxed)
    }
    /// Reads abandoned after `poll_timeout`.
    pub fn timeouts(&self) -> u64 {
        self.timeouts.load(Relaxed)
    }
    /// Wakes received.
    pub fn wakes(&self) -> u64 {
        self.wakes.load(Relaxed)
    }
    /// The settled cursor.
    pub fn cursor(&self) -> i64 {
        self.cursor.load(Relaxed)
    }
    /// Whether the start position is known.
    pub fn started(&self) -> bool {
        self.started.load(Relaxed)
    }

    /// Time since the last poll finished (or since the feed was spawned, before the first).
    pub fn since_last_poll(&self) -> Duration {
        let last = self.epoch + Duration::from_millis(self.last_poll_ms.load(Relaxed));
        Instant::now().saturating_duration_since(last)
    }

    pub(crate) fn poll_finished(&self) {
        self.polls.fetch_add(1, Relaxed);
        let ms = u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX);
        self.last_poll_ms.store(ms, Relaxed);
    }

    pub(crate) fn add(counter: &AtomicU64, n: u64) {
        counter.fetch_add(n, Relaxed);
    }
}

/// OpenTelemetry instruments (feature `otel`), kept alive by the feed handle.
#[cfg(feature = "otel")]
pub(crate) mod otel {
    use std::sync::Arc;

    use opentelemetry::KeyValue;
    use opentelemetry::metrics::{ObservableCounter, ObservableGauge};

    use super::FeedMetrics;

    type Read = fn(&FeedMetrics) -> u64;

    pub(crate) struct Instruments {
        _counters: Vec<ObservableCounter<u64>>,
        _cursor: ObservableGauge<i64>,
    }

    pub(crate) fn register(name: &str, metrics: &Arc<FeedMetrics>) -> Instruments {
        let meter = opentelemetry::global::meter("mbr_feed");
        let label = KeyValue::new("feed", name.to_owned());
        let counters: [(&str, Read); 7] = [
            ("mbr_feed.polls", FeedMetrics::polls),
            ("mbr_feed.sent", FeedMetrics::sent),
            ("mbr_feed.dropped", FeedMetrics::dropped),
            ("mbr_feed.errors", FeedMetrics::errors),
            ("mbr_feed.panics", FeedMetrics::panics),
            ("mbr_feed.timeouts", FeedMetrics::timeouts),
            ("mbr_feed.wakes", FeedMetrics::wakes),
        ];
        let counters = counters
            .into_iter()
            .map(|(instrument, read)| {
                let m = Arc::clone(metrics);
                let l = label.clone();
                meter
                    .u64_observable_counter(instrument)
                    .with_callback(move |o| o.observe(read(&m), std::slice::from_ref(&l)))
                    .build()
            })
            .collect();
        let m = Arc::clone(metrics);
        let cursor = meter
            .i64_observable_gauge("mbr_feed.cursor")
            .with_callback(move |o| o.observe(m.cursor(), std::slice::from_ref(&label)))
            .build();
        Instruments {
            _counters: counters,
            _cursor: cursor,
        }
    }
}
