//! Label sets are closed: every refusal path and the typed alternative.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use mbr_metrics_text::{
    Buckets, Counter, Gauge, LabelNames, LabelValue, MetricsError, Registry, TypedCounter,
    TypedHistogram,
};

#[test]
fn unknown_label_value() {
    let registry = Registry::new();
    let c = registry
        .counter(
            "req_total",
            "h",
            &[("method", &["GET"]), ("status", &["2xx"])],
        )
        .unwrap();
    let err = c.with(&["GET", "teapot"]).unwrap_err();
    assert_eq!(
        err,
        MetricsError::UnknownLabel {
            metric: "req_total",
            label: "status",
            value: "teapot".to_owned(),
        }
    );
    assert_eq!(err.code(), "unknown_label");
    assert_eq!(
        err.to_string(),
        "label value \"teapot\" is not declared for label status of metric req_total"
    );
    assert!(!registry.render().contains("teapot"));
}

#[test]
fn label_arity() {
    let c = Counter::bounded("c", "h", &[("a", &["x"]), ("b", &["y"])]).unwrap();
    let err = c.with(&["x"]).unwrap_err();
    assert_eq!(
        err,
        MetricsError::LabelArity {
            metric: "c",
            expected: 2,
            got: 1
        }
    );
    assert_eq!(err.code(), "label_arity");
}

#[test]
fn duplicate_name() {
    let registry = Registry::new();
    registry.gauge("g", "h", &[]).unwrap();
    let err = registry.gauge("g", "other", &[]).unwrap_err();
    assert_eq!(err, MetricsError::DuplicateName { name: "g" });
    assert_eq!(err.code(), "duplicate_name");
    // The failed registration left nothing behind.
    assert_eq!(registry.snapshot().len(), 1);
}

#[test]
fn invalid_names() {
    for name in ["9bad", "", "has-dash", "sp ace"] {
        let err = Counter::unlabelled(name, "h").unwrap_err();
        assert_eq!(
            err,
            MetricsError::InvalidName {
                name: name.to_owned()
            },
            "{name:?}"
        );
        assert_eq!(err.code(), "invalid_name");
    }
    let err = Gauge::bounded("ok", "h", &[("__reserved", &["x"])]).unwrap_err();
    assert_eq!(
        err,
        MetricsError::InvalidName {
            name: "__reserved".to_owned()
        }
    );
    assert!(Counter::unlabelled("ns:name_total", "h").is_ok());
    assert!(Counter::bounded("ok", "h", &[("_private", &["x"])]).is_ok());
}

#[test]
fn invalid_buckets() {
    assert_eq!(Buckets::new(&[]).unwrap_err(), MetricsError::InvalidBuckets);
    assert_eq!(
        Buckets::new(&[1.0, 0.5]).unwrap_err(),
        MetricsError::InvalidBuckets
    );
    assert_eq!(
        Buckets::new(&[1.0, 1.0]).unwrap_err(),
        MetricsError::InvalidBuckets
    );
    assert_eq!(
        Buckets::new(&[f64::NAN]).unwrap_err(),
        MetricsError::InvalidBuckets
    );
    assert_eq!(
        Buckets::new(&[0.1, f64::INFINITY]).unwrap_err(),
        MetricsError::InvalidBuckets
    );
    assert_eq!(MetricsError::InvalidBuckets.code(), "invalid_buckets");
    assert_eq!(
        Buckets::linear(0.0, 0.5, 3).unwrap().bounds(),
        &[0.0, 0.5, 1.0]
    );
    assert_eq!(
        Buckets::exponential(1.0, 10.0, 3).unwrap().bounds(),
        &[1.0, 10.0, 100.0]
    );
    assert!(Buckets::exponential(0.0, 2.0, 3).is_err());
    assert!(Buckets::linear(0.0, -1.0, 3).is_err());
}

#[derive(Copy, Clone)]
enum Method {
    Get,
    Post,
}

impl LabelValue for Method {
    const NAMES: LabelNames = &["method"];

    fn values(&self) -> Vec<&'static str> {
        vec![match self {
            Self::Get => "GET",
            Self::Post => "POST",
        }]
    }

    fn all() -> Vec<Self> {
        vec![Self::Get, Self::Post]
    }
}

#[test]
fn typed_counter_is_eager_and_infallible() {
    let registry = Registry::new();
    let c = TypedCounter::<Method>::new("typed_total", "h").unwrap();
    registry.register(Arc::new(c.clone())).unwrap();
    // Zero series exist before any increment.
    let before = registry.render();
    assert!(
        before.contains("typed_total{method=\"GET\"} 0\n"),
        "{before}"
    );
    assert!(
        before.contains("typed_total{method=\"POST\"} 0\n"),
        "{before}"
    );
    c.with(Method::Post).inc();
    c.with(Method::Post).add(2);
    assert_eq!(c.with(Method::Post).get(), 3);
    assert!(
        registry
            .render()
            .contains("typed_total{method=\"POST\"} 3\n")
    );

    let h =
        TypedHistogram::<Method>::new("typed_seconds", "h", Buckets::new(&[1.0]).unwrap()).unwrap();
    registry.register(Arc::new(h.clone())).unwrap();
    h.with(Method::Get).observe(0.5);
    h.with(Method::Get).observe(2.0);
    let text = registry.render();
    assert!(
        text.contains("typed_seconds_bucket{method=\"GET\",le=\"1\"} 1\n"),
        "{text}"
    );
    assert!(
        text.contains("typed_seconds_bucket{method=\"GET\",le=\"+Inf\"} 2\n"),
        "{text}"
    );
    assert!(
        text.contains("typed_seconds_sum{method=\"GET\"} 2.5\n"),
        "{text}"
    );
    assert!(
        text.contains("typed_seconds_count{method=\"POST\"} 0\n"),
        "{text}"
    );
}

#[test]
fn label_values_are_escaped() {
    let registry = Registry::new();
    let c = registry
        .counter("esc_total", "h", &[("v", &["a\"b\n\\"])])
        .unwrap();
    c.with(&["a\"b\n\\"]).unwrap().inc();
    assert_eq!(
        registry.render(),
        "# HELP esc_total h\n# TYPE esc_total counter\nesc_total{v=\"a\\\"b\\n\\\\\"} 1\n"
    );
}

#[test]
fn unlabelled_shortcuts() {
    let registry = Registry::new();
    let c = registry.counter("plain_total", "h", &[]).unwrap();
    c.inc();
    c.add(4);
    assert_eq!(c.with(&[]).unwrap().get(), 5);
    let g = registry.gauge("plain_gauge", "h", &[]).unwrap();
    g.set(-7);
    g.inc();
    g.add(2);
    assert_eq!(g.with(&[]).unwrap().get(), -4);
    assert!(registry.render().contains("plain_gauge -4\n"));
}

#[test]
fn registry_is_send_and_sync() {
    const fn assert_sync<T: Send + Sync>() {}
    assert_sync::<Registry>();
    assert_sync::<Counter>();
    assert_sync::<TypedCounter<Method>>();
}
