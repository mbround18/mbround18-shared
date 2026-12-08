//! The `ffmpeg.run` span. Alone in its own binary: tracing caches callsite
//! interest process-wide, so a test running in parallel without a subscriber
//! could hide the span from this one.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, Mutex};

use mbr_ffmpeg::{Ffmpeg, Timeouts};
use tracing::{
    Subscriber,
    field::{Field, Visit},
    span::{Attributes, Id, Record},
};
use tracing_subscriber::{Layer, layer::Context, prelude::*, registry::LookupSpan};

/// Every field recorded on any `ffmpeg.run` span, as `name=value`.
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
        if attrs.metadata().name() == "ffmpeg.run" {
            let mut fields = vec!["new".to_owned()];
            attrs.record(&mut Fields(&mut fields));
            self.0.lock().unwrap().extend(fields);
        }
    }
    fn on_record(&self, id: &Id, values: &Record<'_>, ctx: Context<'_, S>) {
        if ctx.span(id).is_some_and(|s| s.name() == "ffmpeg.run") {
            values.record(&mut Fields(&mut self.0.lock().unwrap()));
        }
    }
}

#[test]
fn each_run_is_an_ffmpeg_run_span_with_its_outcome() {
    let spans = Spans::default();
    let subscriber = tracing_subscriber::registry().with(spans.clone());
    tracing::subscriber::with_default(subscriber, || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let _ = Ffmpeg::new(
                "/nonexistent/ffmpeg",
                "/nonexistent/ffprobe",
                Timeouts::default(),
            )
            .version()
            .await;
        });
    });
    let got = spans.0.lock().unwrap().clone();
    assert!(got.contains(&"new".to_owned()), "{got:?}");
    assert!(got.contains(&"operation=version".to_owned()), "{got:?}");
    assert!(got.contains(&"program=ffmpeg".to_owned()), "{got:?}");
    assert!(
        got.contains(&"outcome=tool_unavailable".to_owned()),
        "{got:?}"
    );
    assert!(got.iter().any(|f| f.starts_with("duration_ms=")), "{got:?}");
}
