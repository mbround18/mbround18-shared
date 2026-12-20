//! [`OtelNoiseLayer`]: at most one `warn`/`error` per exporter crate per minute (research R5b).
//!
//! A collector outage makes the SDK and its HTTP stack log the same failure on every export.
//! This layer wraps the console layer and lets the first such event through, swallows the rest
//! for [`WINDOW`], then precedes the next one with a summary event carrying `suppressed = N`.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use mbr_testkit::{Clock, SystemClock};
use tracing::callsite::{DefaultCallsite, Identifier};
use tracing::field::FieldSet;
use tracing::metadata::Kind;
use tracing::{Event, Level, Metadata, Subscriber, span};
use tracing_subscriber::layer::{Context, Layer};
use tracing_subscriber::registry::LookupSpan;

use crate::subscriber::NOISE_TARGETS;

/// Minimum gap between two console events from the same noise target.
pub(crate) const WINDOW: Duration = Duration::from_secs(60);

/// Target of the summary event. Excluded from the OTLP log bridge (research R4).
pub(crate) const TARGET: &str = "mbr_telemetry::noise";

static SUMMARY_META: Metadata<'static> = Metadata::new(
    "exporter_noise_suppressed",
    TARGET,
    Level::WARN,
    Some(file!()),
    Some(line!()),
    Some(module_path!()),
    FieldSet::new(
        &["message", "target", "suppressed"],
        Identifier(&SUMMARY_CALLSITE),
    ),
    Kind::EVENT,
);
static SUMMARY_CALLSITE: DefaultCallsite = DefaultCallsite::new(&SUMMARY_META);

#[derive(Debug)]
struct Entry {
    last: Instant,
    suppressed: u64,
}

enum Admit {
    Suppress,
    Pass { suppressed: u64 },
}

/// Wraps a layer and throttles noisy exporter diagnostics before they reach it.
pub(crate) struct OtelNoiseLayer<L, C = SystemClock> {
    inner: L,
    clock: C,
    state: Mutex<BTreeMap<&'static str, Entry>>,
}

impl<L, C: Clock> OtelNoiseLayer<L, C> {
    pub(crate) const fn new(inner: L, clock: C) -> Self {
        Self {
            inner,
            clock,
            state: Mutex::new(BTreeMap::new()),
        }
    }

    /// The noise target `meta` belongs to, if it is a `warn`/`error` from one.
    fn noise_root(meta: &Metadata<'_>) -> Option<&'static str> {
        // `Level` orders TRACE > DEBUG > INFO > WARN > ERROR.
        if *meta.level() > Level::WARN {
            return None;
        }
        let target = meta.target();
        NOISE_TARGETS.iter().copied().find(|root| {
            target
                .strip_prefix(root)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with("::"))
        })
    }

    fn admit(&self, root: &'static str) -> Admit {
        let now = self.clock.instant();
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let admit = match state.get_mut(root) {
            Some(entry) if now.duration_since(entry.last) < WINDOW => {
                entry.suppressed += 1;
                Admit::Suppress
            }
            Some(entry) => {
                let suppressed = entry.suppressed;
                entry.suppressed = 0;
                entry.last = now;
                Admit::Pass { suppressed }
            }
            None => {
                state.insert(
                    root,
                    Entry {
                        last: now,
                        suppressed: 0,
                    },
                );
                Admit::Pass { suppressed: 0 }
            }
        };
        drop(state);
        admit
    }
}

impl<L, C, S> Layer<S> for OtelNoiseLayer<L, C>
where
    L: Layer<S>,
    C: Clock + 'static,
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_register_dispatch(&self, subscriber: &tracing::Dispatch) {
        self.inner.on_register_dispatch(subscriber);
    }

    fn on_layer(&mut self, subscriber: &mut S) {
        self.inner.on_layer(subscriber);
    }

    fn register_callsite(
        &self,
        metadata: &'static Metadata<'static>,
    ) -> tracing::subscriber::Interest {
        self.inner.register_callsite(metadata)
    }

    fn enabled(&self, metadata: &Metadata<'_>, ctx: Context<'_, S>) -> bool {
        self.inner.enabled(metadata, ctx)
    }

    fn max_level_hint(&self) -> Option<tracing::level_filters::LevelFilter> {
        self.inner.max_level_hint()
    }

    fn on_new_span(&self, attrs: &span::Attributes<'_>, id: &span::Id, ctx: Context<'_, S>) {
        self.inner.on_new_span(attrs, id, ctx);
    }

    fn on_record(&self, id: &span::Id, values: &span::Record<'_>, ctx: Context<'_, S>) {
        self.inner.on_record(id, values, ctx);
    }

    fn on_follows_from(&self, id: &span::Id, follows: &span::Id, ctx: Context<'_, S>) {
        self.inner.on_follows_from(id, follows, ctx);
    }

    fn event_enabled(&self, event: &Event<'_>, ctx: Context<'_, S>) -> bool {
        self.inner.event_enabled(event, ctx)
    }

    fn on_event(&self, event: &Event<'_>, ctx: Context<'_, S>) {
        if let Some(root) = Self::noise_root(event.metadata()) {
            match self.admit(root) {
                Admit::Suppress => return,
                Admit::Pass { suppressed } if suppressed > 0 => {
                    let message = "exporter diagnostics suppressed";
                    let values: [Option<&dyn tracing::field::Value>; 3] =
                        [Some(&message), Some(&root), Some(&suppressed)];
                    let values = SUMMARY_META.fields().value_set_all(&values);
                    let summary = Event::new(&SUMMARY_META, &values);
                    self.inner.on_event(&summary, ctx.clone());
                }
                Admit::Pass { .. } => {}
            }
        }
        self.inner.on_event(event, ctx);
    }

    fn on_enter(&self, id: &span::Id, ctx: Context<'_, S>) {
        self.inner.on_enter(id, ctx);
    }

    fn on_exit(&self, id: &span::Id, ctx: Context<'_, S>) {
        self.inner.on_exit(id, ctx);
    }

    fn on_close(&self, id: span::Id, ctx: Context<'_, S>) {
        self.inner.on_close(id, ctx);
    }

    fn on_id_change(&self, old: &span::Id, new: &span::Id, ctx: Context<'_, S>) {
        self.inner.on_id_change(old, new, ctx);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::sync::Arc;

    use mbr_testkit::FakeClock;
    use tracing::field::{Field, Visit};
    use tracing_subscriber::Registry;
    use tracing_subscriber::layer::SubscriberExt as _;

    use super::*;

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Seen {
        target: String,
        fields: BTreeMap<String, String>,
    }

    #[derive(Default)]
    struct Recorder(Arc<Mutex<Vec<Seen>>>);

    struct Collect<'a>(&'a mut BTreeMap<String, String>);

    impl Visit for Collect<'_> {
        fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
            self.0.insert(field.name().to_owned(), format!("{value:?}"));
        }
        fn record_str(&mut self, field: &Field, value: &str) {
            self.0.insert(field.name().to_owned(), value.to_owned());
        }
    }

    impl<S: Subscriber> Layer<S> for Recorder {
        fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
            let mut fields = BTreeMap::new();
            event.record(&mut Collect(&mut fields));
            self.0.lock().unwrap().push(Seen {
                target: event.metadata().target().to_owned(),
                fields,
            });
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

    fn run(clock: &FakeClock, body: impl FnOnce()) -> Vec<Seen> {
        let recorder = Recorder::default();
        let seen = Arc::clone(&recorder.0);
        let layer = OtelNoiseLayer::new(recorder, clock.clone());
        keep_callsites_interested();
        tracing::subscriber::with_default(Registry::default().with(layer), body);
        seen.lock().unwrap().clone()
    }

    #[test]
    fn one_per_target_per_window() {
        let clock = FakeClock::epoch();
        let seen = run(&clock, || {
            tracing::warn!(target: "opentelemetry_sdk", "export failed 1");
            tracing::error!(target: "opentelemetry_sdk::trace", "export failed 2");
            tracing::warn!(target: "hyper::client", "connect failed");
            tracing::warn!(target: "myapp", "unrelated 1");
            tracing::warn!(target: "myapp", "unrelated 2");
            clock.advance(Duration::from_secs(61));
            tracing::warn!(target: "opentelemetry_sdk", "export failed 3");
        });
        let messages: Vec<&str> = seen.iter().map(|s| s.fields["message"].as_str()).collect();
        assert_eq!(
            messages,
            [
                "export failed 1",
                "connect failed",
                "unrelated 1",
                "unrelated 2",
                "exporter diagnostics suppressed",
                "export failed 3",
            ]
        );
        let summary = &seen[4];
        assert_eq!(summary.target, TARGET);
        assert_eq!(summary.fields["target"], "opentelemetry_sdk");
        assert_eq!(summary.fields["suppressed"], "1");
    }

    #[test]
    fn info_from_noise_targets_is_untouched() {
        let clock = FakeClock::epoch();
        let seen = run(&clock, || {
            tracing::info!(target: "hyper", "a");
            tracing::info!(target: "hyper", "b");
            tracing::debug!(target: "hyper", "c");
        });
        assert_eq!(seen.len(), 3);
    }

    #[test]
    fn no_summary_without_suppression() {
        let clock = FakeClock::epoch();
        let seen = run(&clock, || {
            tracing::warn!(target: "tonic", "a");
            clock.advance(Duration::from_secs(120));
            tracing::warn!(target: "tonic", "b");
        });
        assert_eq!(seen.len(), 2);
        assert!(seen.iter().all(|s| s.target == "tonic"));
    }
}
