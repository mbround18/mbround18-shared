//! Counters. Labels are the cache name only; never a key, a digest or a value.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// One cache's counters. Every counter only grows.
#[derive(Debug, Default)]
pub struct CacheMetrics {
    pub(crate) hits: AtomicU64,
    pub(crate) misses: AtomicU64,
    pub(crate) forgets_local: AtomicU64,
    pub(crate) forgets_remote: AtomicU64,
    pub(crate) refused_fills: AtomicU64,
    pub(crate) clears: AtomicU64,
    pub(crate) evictions: AtomicU64,
    pub(crate) bad_payloads: AtomicU64,
}

macro_rules! readers {
    ($($name:ident: $doc:literal),* $(,)?) => {
        impl CacheMetrics {
            $(
                #[doc = $doc]
                pub fn $name(&self) -> u64 {
                    self.$name.load(Relaxed)
                }
            )*
        }
    };
}

readers! {
    hits: "Reads that found a live entry.",
    misses: "Reads that found nothing, or an expired entry.",
    forgets_local: "Keys forgotten by this process.",
    forgets_remote: "Keys forgotten because another replica announced them.",
    refused_fills: "Values not stored because their key was forgotten or cleared after the read began, or the read took longer than `max_load_time`.",
    clears: "Whole-cache clears (local, or after a transport gap).",
    evictions: "Live entries dropped to stay under `max_entries`.",
    bad_payloads: "Received invalidations that were malformed or for another namespace.",
}

impl CacheMetrics {
    pub(crate) fn bump(counter: &AtomicU64, n: u64) {
        counter.fetch_add(n, Relaxed);
    }
}

#[cfg(feature = "otel")]
pub(crate) mod otel {
    use std::sync::Arc;

    use opentelemetry::KeyValue;
    use opentelemetry::metrics::ObservableCounter;

    use super::CacheMetrics;

    type Read = fn(&CacheMetrics) -> u64;

    pub(crate) struct Instruments {
        _counters: Vec<ObservableCounter<u64>>,
    }

    pub(crate) fn register(name: &str, metrics: &Arc<CacheMetrics>) -> Instruments {
        let meter = opentelemetry::global::meter("mbr_cache");
        let label = KeyValue::new("cache", name.to_owned());
        let counters: [(&str, Read); 8] = [
            ("mbr_cache.hits", CacheMetrics::hits),
            ("mbr_cache.misses", CacheMetrics::misses),
            ("mbr_cache.forgets_local", CacheMetrics::forgets_local),
            ("mbr_cache.forgets_remote", CacheMetrics::forgets_remote),
            ("mbr_cache.refused_fills", CacheMetrics::refused_fills),
            ("mbr_cache.clears", CacheMetrics::clears),
            ("mbr_cache.evictions", CacheMetrics::evictions),
            ("mbr_cache.bad_payloads", CacheMetrics::bad_payloads),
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
        Instruments {
            _counters: counters,
        }
    }
}
