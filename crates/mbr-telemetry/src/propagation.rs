//! W3C `traceparent`/`tracestate`/`baggage` propagation over HTTP headers (and gRPC metadata).

use std::sync::Once;

use opentelemetry::Context;
use opentelemetry::global;
use opentelemetry::propagation::TextMapPropagator;
use opentelemetry_http::{HeaderExtractor, HeaderInjector};
use opentelemetry_sdk::propagation::{BaggagePropagator, TraceContextPropagator};
use tracing_opentelemetry::OpenTelemetrySpanExt as _;

static PROPAGATOR: Once = Once::new();

/// Install the composite `TraceContext` + `Baggage` propagator once per process.
pub(crate) fn install_propagator() {
    PROPAGATOR.call_once(|| {
        let composite = opentelemetry::propagation::TextMapCompositePropagator::new(vec![
            Box::new(TraceContextPropagator::new()) as Box<dyn TextMapPropagator + Send + Sync>,
            Box::new(BaggagePropagator::new()),
        ]);
        global::set_text_map_propagator(composite);
    });
}

/// The `OTel` context of the current `tracing` span.
#[must_use]
pub fn current_context() -> Context {
    tracing::Span::current().context()
}

/// Write the current span's context into outgoing request headers.
pub fn inject(headers: &mut http::HeaderMap) {
    inject_context(&current_context(), headers);
}

/// Write `cx` into outgoing request headers.
pub fn inject_context(cx: &Context, headers: &mut http::HeaderMap) {
    install_propagator();
    global::get_text_map_propagator(|propagator| {
        propagator.inject_context(cx, &mut HeaderInjector(headers));
    });
}

/// Read the remote parent from incoming request headers. Missing or malformed headers yield a
/// context without a remote span, so the span becomes a trace root.
#[must_use]
pub fn extract(headers: &http::HeaderMap) -> Context {
    install_propagator();
    global::get_text_map_propagator(|propagator| propagator.extract(&HeaderExtractor(headers)))
}

/// Write the current span's context into outgoing gRPC metadata.
#[cfg(feature = "otlp-grpc")]
pub fn inject_metadata(metadata: &mut tonic::metadata::MetadataMap) {
    struct MetadataInjector<'a>(&'a mut tonic::metadata::MetadataMap);

    impl opentelemetry::propagation::Injector for MetadataInjector<'_> {
        fn set(&mut self, key: &str, value: String) {
            if let (Ok(key), Ok(value)) = (
                tonic::metadata::MetadataKey::from_bytes(key.as_bytes()),
                value.parse::<tonic::metadata::MetadataValue<tonic::metadata::Ascii>>(),
            ) {
                self.0.insert(key, value);
            }
        }
    }

    install_propagator();
    let cx = current_context();
    global::get_text_map_propagator(|propagator| {
        propagator.inject_context(&cx, &mut MetadataInjector(metadata));
    });
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use opentelemetry::trace::{
        SpanContext, SpanId, TraceContextExt as _, TraceFlags, TraceId, TraceState,
    };

    fn remote() -> Context {
        Context::new().with_remote_span_context(SpanContext::new(
            TraceId::from_hex("0af7651916cd43dd8448eb211c80319c").unwrap(),
            SpanId::from_hex("00f067aa0ba902b7").unwrap(),
            TraceFlags::SAMPLED,
            true,
            TraceState::default(),
        ))
    }

    #[test]
    fn round_trip_through_headers() {
        let mut headers = http::HeaderMap::new();
        inject_context(&remote(), &mut headers);
        let traceparent = headers.get("traceparent").unwrap().to_str().unwrap();
        assert_eq!(
            traceparent,
            "00-0af7651916cd43dd8448eb211c80319c-00f067aa0ba902b7-01"
        );
        let cx = extract(&headers);
        let span = cx.span();
        assert_eq!(
            span.span_context().trace_id(),
            TraceId::from_hex("0af7651916cd43dd8448eb211c80319c").unwrap()
        );
        assert!(span.span_context().is_remote());
    }

    #[test]
    fn malformed_header_is_a_root() {
        let mut headers = http::HeaderMap::new();
        headers.insert("traceparent", "garbage".parse().unwrap());
        let cx = extract(&headers);
        assert!(!cx.span().span_context().is_valid());
        assert!(
            !extract(&http::HeaderMap::new())
                .span()
                .span_context()
                .is_valid()
        );
    }

    #[cfg(feature = "otlp-grpc")]
    #[test]
    fn metadata_injection_without_span_is_a_noop() {
        let mut metadata = tonic::metadata::MetadataMap::new();
        inject_metadata(&mut metadata);
        assert!(metadata.get("traceparent").is_none());
    }
}
