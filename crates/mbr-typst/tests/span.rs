//! The `typst.render` span. Alone in its own binary: tracing caches callsite
//! interest process-wide, so a test running in parallel without a subscriber
//! could hide the span from this one.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assigning_clones)]

mod common;

use std::sync::{Arc, Mutex};

use common::{brand, content, options, sample};
use mbr_typst::render_pdf;
use tracing::{
    Subscriber,
    field::{Field, Visit},
    span::{Attributes, Id, Record},
};
use tracing_subscriber::{Layer, layer::Context, prelude::*, registry::LookupSpan};

#[derive(Clone, Default)]
struct Spans(Arc<Mutex<Vec<String>>>);

struct Fields<'a>(&'a mut Vec<String>);

impl Visit for Fields<'_> {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.push(format!("{}={value}", field.name()));
    }
    fn record_u64(&mut self, field: &Field, value: u64) {
        self.0.push(format!("{}={value}", field.name()));
    }
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.0.push(format!("{}={value:?}", field.name()));
    }
}

impl<S: Subscriber + for<'a> LookupSpan<'a>> Layer<S> for Spans {
    fn on_new_span(&self, attrs: &Attributes<'_>, _: &Id, _: Context<'_, S>) {
        if attrs.metadata().name() == "typst.render" {
            let mut fields = vec!["new".to_owned()];
            attrs.record(&mut Fields(&mut fields));
            self.0.lock().unwrap().extend(fields);
        }
    }
    fn on_record(&self, id: &Id, values: &Record<'_>, ctx: Context<'_, S>) {
        if ctx.span(id).is_some_and(|s| s.name() == "typst.render") {
            values.record(&mut Fields(&mut self.0.lock().unwrap()));
        }
    }
}

#[test]
fn each_render_is_a_typst_render_span_with_its_outcome() {
    let spans = Spans::default();
    let subscriber = tracing_subscriber::registry().with(spans.clone());
    tracing::subscriber::with_default(subscriber, || {
        render_pdf(&sample(), &brand(), "sample", &content(), &options()).unwrap();
        let mut capped = options();
        capped.max_pages = Some(1);
        render_pdf(&sample(), &brand(), "sample", &content(), &capped).unwrap_err();
    });
    let got = spans.0.lock().unwrap().clone();
    for want in [
        "document=sample",
        "templates.version=1",
        "pages=2",
        "outcome=ok",
        "outcome=too_many_pages",
    ] {
        assert!(
            got.contains(&want.to_owned()),
            "{want} missing from {got:?}"
        );
    }
    assert!(got.iter().any(|f| f.starts_with("duration_ms=")), "{got:?}");
    // Content never reaches the span.
    assert!(!got.iter().any(|f| f.contains("Harbour")), "{got:?}");
}
