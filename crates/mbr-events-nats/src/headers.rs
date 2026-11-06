//! Header conversion between the core [`HeaderMap`] and `async_nats::HeaderMap`, plus W3C trace
//! context propagation (behind the `otel` feature).

use mbr_events_core::HeaderMap;

/// Core → NATS. Multi-valued headers are appended in order.
#[must_use]
pub fn to_nats(headers: &HeaderMap) -> async_nats::HeaderMap {
    let mut out = async_nats::HeaderMap::new();
    for (name, value) in headers.iter() {
        out.append(name, value);
    }
    out
}

/// NATS → core.
#[must_use]
pub fn from_nats(headers: Option<&async_nats::HeaderMap>) -> HeaderMap {
    let mut out = HeaderMap::new();
    if let Some(h) = headers {
        for (name, values) in h.iter() {
            for v in values {
                out.append(
                    <async_nats::HeaderName as AsRef<str>>::as_ref(name),
                    v.as_str(),
                );
            }
        }
    }
    out
}

/// Write `traceparent`/`tracestate` from the current `tracing` span into `headers`.
///
/// A no-op unless the `otel` feature is on and the current span carries an OpenTelemetry
/// context.
#[allow(
    clippy::missing_const_for_fn,
    reason = "const only without the `otel` feature; the signature must not vary by feature"
)]
pub fn inject_trace(headers: &mut HeaderMap) {
    #[cfg(feature = "otel")]
    otel::inject(headers);
    #[cfg(not(feature = "otel"))]
    let _ = headers;
}

/// Read `traceparent`/`tracestate` from `headers` and set the current span's parent.
///
/// A no-op unless the `otel` feature is on.
#[allow(
    clippy::missing_const_for_fn,
    reason = "const only without the `otel` feature; the signature must not vary by feature"
)]
pub fn extract_trace(headers: &HeaderMap) {
    #[cfg(feature = "otel")]
    otel::extract(headers);
    #[cfg(not(feature = "otel"))]
    let _ = headers;
}

#[cfg(feature = "otel")]
mod otel {
    use mbr_events_core::HeaderMap;
    use opentelemetry::propagation::{Extractor, Injector, TextMapPropagator as _};
    use opentelemetry_sdk::propagation::TraceContextPropagator;
    use tracing_opentelemetry::OpenTelemetrySpanExt as _;

    struct Carrier<'a>(&'a mut HeaderMap);

    impl Injector for Carrier<'_> {
        fn set(&mut self, key: &str, value: String) {
            self.0.insert(key, value);
        }
    }

    struct Reader<'a>(&'a HeaderMap);

    impl Extractor for Reader<'_> {
        fn get(&self, key: &str) -> Option<&str> {
            self.0.get(key)
        }

        fn keys(&self) -> Vec<&str> {
            self.0.as_map().keys().map(String::as_str).collect()
        }
    }

    pub(super) fn inject(headers: &mut HeaderMap) {
        let cx = tracing::Span::current().context();
        TraceContextPropagator::new().inject_context(&cx, &mut Carrier(headers));
    }

    pub(super) fn extract(headers: &HeaderMap) {
        let cx = TraceContextPropagator::new().extract(&Reader(headers));
        // Fails only when the span has no OpenTelemetry layer; nothing to propagate then.
        let _ = tracing::Span::current().set_parent(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_multi_values() {
        let mut h = HeaderMap::new();
        h.insert("Nats-Msg-Id", "abc");
        h.append("X-Multi", "1");
        h.append("X-Multi", "2");
        let nats = to_nats(&h);
        assert_eq!(
            nats.get("Nats-Msg-Id").map(async_nats::HeaderValue::as_str),
            Some("abc")
        );
        let back = from_nats(Some(&nats));
        assert_eq!(back.get("Nats-Msg-Id"), Some("abc"));
        assert_eq!(back.get_all("X-Multi"), ["1", "2"]);
        assert!(from_nats(None).is_empty());
    }

    #[test]
    fn trace_helpers_never_panic_without_a_subscriber() {
        let mut h = HeaderMap::new();
        inject_trace(&mut h);
        extract_trace(&h);
    }
}
