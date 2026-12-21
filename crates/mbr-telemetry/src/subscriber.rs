//! Compose the `tracing` subscriber: `EnvFilter` + console layer (+ `OTel` layers when exporting).

use std::io::{IsTerminal as _, Write};

use tracing_subscriber::Layer;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::{EnvFilter, Registry};

use crate::config::{LogFormat, LogSink, TelemetryConfig};

/// Targets quietened to `warn` unless the user's filter mentions them (research R5a).
pub(crate) const NOISE_TARGETS: &[&str] = &[
    "opentelemetry",
    "opentelemetry_sdk",
    "opentelemetry_otlp",
    "hyper",
    "hyper_util",
    "h2",
    "tonic",
    "reqwest",
    "rustls",
];

const DEFAULT_FILTER: &str = "info";

/// The registry with the log filter applied; every other layer stacks on this.
type Filtered = tracing_subscriber::layer::Layered<EnvFilter, Registry>;
type BoxedLayer = Box<dyn Layer<Filtered> + Send + Sync>;

/// Warnings that must wait until the subscriber is installed so they reach the console.
#[derive(Debug, Default)]
pub(crate) struct Deferred(pub(crate) Vec<String>);

/// Append `target=warn` for every noise target the user's directives do not already mention.
pub(crate) fn merge_directives(user: &str) -> String {
    let mut out = user.trim().to_owned();
    if out.is_empty() {
        out.push_str(DEFAULT_FILTER);
    }
    for target in NOISE_TARGETS {
        if mentions_target(&out, target) {
            continue;
        }
        out.push(',');
        out.push_str(target);
        out.push_str("=warn");
    }
    out
}

fn mentions_target(directives: &str, target: &str) -> bool {
    directives.split(',').any(|d| {
        let d = d.trim();
        let name = d.split(['=', '[']).next().unwrap_or("");
        name == target || name.starts_with(&format!("{target}::"))
    })
}

/// The filter from `config.log_filter` (or `info`) plus noise directives. An unparsable user
/// filter falls back to the default and is reported in `deferred`.
pub(crate) fn build_filter(config: &TelemetryConfig, deferred: &mut Deferred) -> EnvFilter {
    let user = config.log_filter.as_deref().unwrap_or(DEFAULT_FILTER);
    match EnvFilter::try_new(merge_directives(user)) {
        Ok(filter) => filter,
        Err(e) => {
            deferred.0.push(format!(
                "invalid log filter directives ({e}); using `{DEFAULT_FILTER}`"
            ));
            EnvFilter::try_new(merge_directives(DEFAULT_FILTER))
                .unwrap_or_else(|_| EnvFilter::new(DEFAULT_FILTER))
        }
    }
}

/// `MakeWriter` over a [`LogSink`].
#[derive(Clone)]
pub(crate) struct SinkWriter(LogSink);

impl<'a> MakeWriter<'a> for SinkWriter {
    type Writer = Box<dyn Write + Send>;

    fn make_writer(&'a self) -> Self::Writer {
        match &self.0 {
            LogSink::Stderr => Box::new(std::io::stderr()),
            LogSink::Stdout => Box::new(std::io::stdout()),
            LogSink::Writer(make) => make(),
        }
    }
}

fn sink_is_terminal(sink: &LogSink) -> bool {
    match sink {
        LogSink::Stderr => std::io::stderr().is_terminal(),
        LogSink::Stdout => std::io::stdout().is_terminal(),
        LogSink::Writer(_) => false,
    }
}

/// The console layer for `config.log_format` / `config.log_sink`.
#[cfg_attr(
    feature = "json",
    allow(unused_variables, clippy::needless_pass_by_ref_mut)
)]
pub(crate) fn fmt_layer(config: &TelemetryConfig, deferred: &mut Deferred) -> BoxedLayer {
    let writer = SinkWriter(config.log_sink.clone());
    let ansi = sink_is_terminal(&config.log_sink);
    let base = tracing_subscriber::fmt::layer()
        .with_writer(writer)
        .with_ansi(ansi)
        .with_target(true);
    match config.log_format {
        LogFormat::Text => Box::new(base),
        #[cfg(feature = "json")]
        LogFormat::Json => Box::new(
            base.json()
                .flatten_event(true)
                .with_current_span(true)
                .with_span_list(false),
        ),
        #[cfg(not(feature = "json"))]
        LogFormat::Json => {
            deferred.0.push(
                "LogFormat::Json requested but the `json` cargo feature is not compiled; using text"
                    .to_owned(),
            );
            Box::new(base)
        }
    }
}

/// Filter + console (+ `OTel` span layer and log bridge when the providers exist), ready for
/// `set_global_default` or `set_default`.
pub(crate) fn compose(
    config: &TelemetryConfig,
    #[cfg(feature = "otlp")] providers: Option<&crate::guard::Providers>,
    deferred: &mut Deferred,
) -> Box<dyn tracing::Subscriber + Send + Sync> {
    // The filter wraps the registry on its own, beneath the other layers. Inside the `Vec` it
    // would gate nothing: a `Vec` caches each callsite at the most permissive interest of its
    // members, so with the console layer beside it every event was "always" enabled and the
    // filter was never asked (kicad-mcp: `--log warn` printed trace output).
    #[cfg_attr(not(feature = "otlp"), allow(unused_mut))]
    let mut layers: Vec<BoxedLayer> = vec![Box::new(crate::noise::OtelNoiseLayer::new(
        fmt_layer(config, deferred),
        mbr_testkit::SystemClock,
    ))];
    #[cfg(feature = "otlp")]
    if let Some(providers) = providers {
        layers.extend(otel_layers(providers));
    }
    Box::new(
        Registry::default()
            .with(build_filter(config, deferred))
            .with(layers),
    )
}

#[cfg(feature = "otlp")]
fn otel_layers(providers: &crate::guard::Providers) -> Vec<BoxedLayer> {
    use opentelemetry::trace::TracerProvider as _;
    use tracing_subscriber::filter::filter_fn;

    let mut layers: Vec<BoxedLayer> = Vec::new();
    if let Some(tracer) = &providers.tracer {
        let layer = tracing_opentelemetry::layer()
            .with_tracer(tracer.tracer("mbr-telemetry"))
            .with_error_records_to_exceptions(true);
        layers.push(Box::new(layer));
    }
    if let Some(logger) = &providers.logger {
        // Research R4: the SDK's own diagnostics must not be shipped back through the pipeline.
        let bridge = opentelemetry_appender_tracing::layer::OpenTelemetryTracingBridge::new(logger)
            .with_filter(filter_fn(|meta| {
                !meta.target().starts_with("opentelemetry")
                    && !meta.target().starts_with("mbr_telemetry::noise")
            }));
        layers.push(Box::new(bridge));
    }
    layers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_directives_are_appended() {
        let merged = merge_directives("info");
        assert!(merged.starts_with("info,"), "{merged}");
        for target in NOISE_TARGETS {
            assert!(merged.contains(&format!("{target}=warn")), "{merged}");
        }
        assert_eq!(merged.matches("hyper=warn").count(), 1);
    }

    #[test]
    fn user_directive_is_not_overridden() {
        let merged = merge_directives("info,hyper=trace");
        assert!(merged.contains("hyper=trace"), "{merged}");
        assert!(!merged.contains("hyper=warn"), "{merged}");
        // A module path under the target counts as mentioning it.
        let merged = merge_directives("hyper::proto=debug");
        assert!(!merged.contains("hyper=warn"), "{merged}");
        // Span-field directives are recognised too.
        let merged = merge_directives("tonic[request]=debug");
        assert!(!merged.contains("tonic=warn"), "{merged}");
        // Prefix matches on other crates do not count.
        let merged = merge_directives("hyper_util=info");
        assert!(merged.contains("hyper=warn"), "{merged}");
        assert!(!merged.contains("hyper_util=warn"), "{merged}");
    }

    #[test]
    fn empty_filter_is_info() {
        assert!(merge_directives("  ").starts_with("info,"));
    }

    #[test]
    fn invalid_filter_falls_back_and_defers_a_warning() {
        let config = TelemetryConfig::builder().log_filter("[[[").finish();
        let mut deferred = Deferred::default();
        let _filter = build_filter(&config, &mut deferred);
        assert_eq!(deferred.0.len(), 1, "{deferred:?}");
        assert!(deferred.0[0].contains("invalid log filter"));
    }
}
