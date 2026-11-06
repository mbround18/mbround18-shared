//! [`TextMetricsBridge`]: expose an `mbr-metrics-text` [`Registry`] through an `OTel` meter
//! (research R11), so `/metrics` and OTLP report the same numbers without double counting.

use std::sync::Arc;

use mbr_metrics_text::{Family, Kind, Registry, Sample, SampleValue};
use opentelemetry::KeyValue;
use opentelemetry::metrics::{AsyncInstrument, Meter, ObservableCounter, ObservableGauge};

/// Keeps the observable instruments (and their callbacks) alive. Drop it to stop bridging.
///
/// One instrument is created per family present in the registry at [`register`] time; families
/// registered later are not bridged. Counters lose their `_total` suffix (the `OTel` convention),
/// gauges are exported as `f64`, and histograms become three cumulative counters: `<name>_count`,
/// `<name>_sum` and `<name>_bucket` with attribute `le`, because `OTel` has no observable
/// histogram.
///
/// [`register`]: TextMetricsBridge::register
#[must_use = "dropping the bridge unregisters its callbacks"]
#[derive(Debug)]
pub struct TextMetricsBridge {
    _u64: Vec<ObservableCounter<u64>>,
    _f64: Vec<ObservableCounter<f64>>,
    _gauges: Vec<ObservableGauge<f64>>,
}

/// Instruments collected while registering, before they are moved into the bridge.
#[derive(Default)]
struct Instruments {
    u64: Vec<ObservableCounter<u64>>,
    f64: Vec<ObservableCounter<f64>>,
    gauges: Vec<ObservableGauge<f64>>,
}

impl TextMetricsBridge {
    /// Create one observable instrument per family currently in `registry`.
    ///
    /// ```no_run
    /// # #[cfg(feature = "metrics-text")] {
    /// use std::sync::Arc;
    /// use mbr_metrics_text::Registry;
    /// use mbr_telemetry::bridge::TextMetricsBridge;
    ///
    /// let registry = Arc::new(Registry::new());
    /// let hits = registry.counter("hits_total", "Hits", &[]).unwrap();
    /// let meter = opentelemetry::global::meter("my-service");
    /// let _bridge = TextMetricsBridge::register(&registry, &meter);
    /// hits.inc();
    /// # }
    /// ```
    pub fn register(registry: &Arc<Registry>, meter: &Meter) -> Self {
        let mut bridge = Instruments::default();
        for family in registry.snapshot() {
            let name: &'static str = family.name;
            let help = family.help;
            match family.kind {
                Kind::Counter => {
                    let otel_name = name.strip_suffix("_total").unwrap_or(name);
                    bridge.u64.push(
                        meter
                            .u64_observable_counter(otel_name)
                            .with_description(help)
                            .with_callback(observe_family(registry, name, "", as_u64))
                            .build(),
                    );
                }
                Kind::Gauge => bridge.gauges.push(
                    meter
                        .f64_observable_gauge(name)
                        .with_description(help)
                        .with_callback(observe_family(registry, name, "", as_f64))
                        .build(),
                ),
                Kind::Histogram => {
                    bridge.u64.push(
                        meter
                            .u64_observable_counter(format!("{name}_count"))
                            .with_description(help)
                            .with_callback(observe_family(registry, name, "_count", as_u64))
                            .build(),
                    );
                    bridge.f64.push(
                        meter
                            .f64_observable_counter(format!("{name}_sum"))
                            .with_description(help)
                            .with_callback(observe_family(registry, name, "_sum", as_f64))
                            .build(),
                    );
                    bridge.u64.push(
                        meter
                            .u64_observable_counter(format!("{name}_bucket"))
                            .with_description(help)
                            .with_callback(observe_family(registry, name, "_bucket", as_u64))
                            .build(),
                    );
                }
            }
        }
        Self {
            _u64: bridge.u64,
            _f64: bridge.f64,
            _gauges: bridge.gauges,
        }
    }
}

fn as_u64(value: SampleValue) -> Option<u64> {
    match value {
        SampleValue::U64(v) => Some(v),
        SampleValue::I64(v) => u64::try_from(v).ok(),
        SampleValue::F64(_) => None,
    }
}

#[allow(clippy::cast_precision_loss, clippy::unnecessary_wraps)]
const fn as_f64(value: SampleValue) -> Option<f64> {
    // `Option` keeps the signature shared with `as_u64` for `observe_family`.
    Some(match value {
        SampleValue::U64(v) => v as f64,
        SampleValue::I64(v) => v as f64,
        SampleValue::F64(v) => v,
    })
}

fn attributes(sample: &Sample) -> Vec<KeyValue> {
    sample
        .labels
        .iter()
        .map(|(k, v)| KeyValue::new(*k, v.to_string()))
        .collect()
}

/// A callback that reports every sample of `family`/`suffix` from a fresh snapshot.
fn observe_family<T: 'static>(
    registry: &Arc<Registry>,
    family: &'static str,
    suffix: &'static str,
    convert: fn(SampleValue) -> Option<T>,
) -> impl Fn(&dyn AsyncInstrument<T>) + Send + Sync + 'static {
    let registry = Arc::clone(registry);
    move |instrument| {
        let snapshot = registry.snapshot();
        let Some(Family { samples, .. }) = snapshot.iter().find(|f| f.name == family) else {
            return;
        };
        for sample in samples.iter().filter(|s| s.suffix == suffix) {
            if let Some(value) = convert(sample.value) {
                instrument.observe(value, &attributes(sample));
            }
        }
    }
}
