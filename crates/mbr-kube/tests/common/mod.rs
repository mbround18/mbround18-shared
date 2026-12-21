//! Shared fixtures for the offline controller tests.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use k8s_openapi::api::core::v1::ConfigMap;
use kube::api::ObjectMeta;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::{Context, SubscriberExt as _};
use tracing_subscriber::registry::LookupSpan;

type FieldMap = BTreeMap<String, String>;
type Shared<T> = Arc<Mutex<Vec<T>>>;

pub(crate) const NS: &str = "default";

pub(crate) fn cm(name: &str, finalizers: &[&str]) -> ConfigMap {
    ConfigMap {
        metadata: ObjectMeta {
            name: Some(name.to_owned()),
            namespace: Some(NS.to_owned()),
            resource_version: Some("1".to_owned()),
            finalizers: (!finalizers.is_empty())
                .then(|| finalizers.iter().map(|f| (*f).to_owned()).collect()),
            ..ObjectMeta::default()
        },
        ..ConfigMap::default()
    }
}

/// Yield until `cond` holds (the spawned readiness task needs a turn).
pub(crate) async fn eventually(cond: impl Fn() -> bool) -> bool {
    for _ in 0..200 {
        if cond() {
            return true;
        }
        tokio::task::yield_now().await;
    }
    cond()
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Recorded {
    /// (span name, fields) as created, with later `record` calls merged in.
    pub(crate) spans: Shared<(String, FieldMap)>,
    /// (level, message, fields).
    pub(crate) events: Shared<(Level, String, FieldMap)>,
}

impl Recorded {
    pub(crate) fn warns(&self, needle: &str) -> usize {
        self.events
            .lock()
            .unwrap()
            .iter()
            .filter(|(l, m, _)| *l == Level::WARN && m.contains(needle))
            .count()
    }

    pub(crate) fn span(&self, name: &str) -> Option<BTreeMap<String, String>> {
        self.spans
            .lock()
            .unwrap()
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, f)| f.clone())
    }
}

/// Record spans and events on the current thread until the guard drops.
pub(crate) fn record() -> (Recorded, tracing::subscriber::DefaultGuard) {
    let rec = Recorded::default();
    let sub = tracing_subscriber::registry().with(RecLayer(rec.clone()));
    keep_callsites_interested();
    (rec, tracing::subscriber::set_default(sub))
}

struct RecLayer(Recorded);

#[derive(Default)]
struct Fields(BTreeMap<String, String>);

impl Visit for Fields {
    fn record_str(&mut self, f: &Field, v: &str) {
        self.0.insert(f.name().to_owned(), v.to_owned());
    }
    fn record_debug(&mut self, f: &Field, v: &dyn std::fmt::Debug) {
        self.0.insert(f.name().to_owned(), format!("{v:?}"));
    }
}

struct SpanIdx(usize);

impl<S: Subscriber + for<'a> LookupSpan<'a>> Layer<S> for RecLayer {
    fn on_new_span(&self, attrs: &Attributes<'_>, id: &Id, ctx: Context<'_, S>) {
        let mut f = Fields::default();
        attrs.record(&mut f);
        let mut spans = self.0.spans.lock().unwrap();
        spans.push((attrs.metadata().name().to_owned(), f.0));
        if let Some(span) = ctx.span(id) {
            span.extensions_mut().insert(SpanIdx(spans.len() - 1));
        }
    }

    fn on_record(&self, id: &Id, values: &Record<'_>, ctx: Context<'_, S>) {
        let mut f = Fields::default();
        values.record(&mut f);
        if let Some(span) = ctx.span(id)
            && let Some(idx) = span.extensions().get::<SpanIdx>()
        {
            self.0.spans.lock().unwrap()[idx.0].1.extend(f.0);
        }
    }

    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let mut f = Fields::default();
        event.record(&mut f);
        let msg = f.0.remove("message").unwrap_or_default();
        self.0
            .events
            .lock()
            .unwrap()
            .push((*event.metadata().level(), msg, f.0));
    }
}

/// Keeps one always-interested subscriber registered for the whole process.
///
/// `tracing` caches, per callsite, whether any registered subscriber is interested. A callsite
/// first reached on a thread with no subscriber can cache "never" at the moment another thread
/// installs its own, and that thread's capture then misses the event. With this one held, the
/// cache can only say "always", so each thread's own default decides. It is nobody's default,
/// so it records nothing and leaves the global default free.
fn keep_callsites_interested() {
    static KEEP: std::sync::OnceLock<tracing::Dispatch> = std::sync::OnceLock::new();
    KEEP.get_or_init(|| tracing::Dispatch::new(tracing_subscriber::registry()));
}
