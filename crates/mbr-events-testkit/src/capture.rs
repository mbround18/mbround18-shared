//! Capture `tracing` spans and events on the current thread and assert on their fields.

use std::collections::{BTreeMap, HashMap};
use std::fmt::{self, Write as _};
use std::sync::{Arc, Mutex};

use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::subscriber::DefaultGuard;
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::{Context, SubscriberExt as _};
use tracing_subscriber::registry::{LookupSpan, Registry};

/// A recorded span (fields from creation plus every later `record`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturedSpan {
    /// Span name.
    pub name: String,
    /// Target.
    pub target: String,
    /// Level.
    pub level: Level,
    /// Fields, strings rendered with `Display`, everything else with `Debug`.
    pub fields: BTreeMap<String, String>,
}

impl CapturedSpan {
    /// Field value or `None`.
    #[must_use]
    pub fn field(&self, name: &str) -> Option<&str> {
        self.fields.get(name).map(String::as_str)
    }
}

/// A recorded event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturedEvent {
    /// Level.
    pub level: Level,
    /// Target.
    pub target: String,
    /// The `message` field, or empty.
    pub message: String,
    /// Other fields.
    pub fields: BTreeMap<String, String>,
    /// Name of the innermost enclosing span, when any.
    pub span: Option<String>,
}

#[derive(Default)]
struct Store {
    spans: Vec<CapturedSpan>,
    open: HashMap<u64, usize>,
    events: Vec<CapturedEvent>,
}

type Shared = Arc<Mutex<Store>>;

/// Start recording spans and events emitted **on the current thread** until the returned
/// value is dropped (`tracing::subscriber::set_default`). Use the current-thread tokio flavour.
#[must_use = "recording stops when the TracingCapture is dropped"]
pub fn tracing_capture() -> TracingCapture {
    let store: Shared = Arc::default();
    let subscriber = Registry::default().with(Recorder {
        store: Arc::clone(&store),
    });
    keep_callsites_interested();
    let guard = tracing::subscriber::set_default(subscriber);
    TracingCapture {
        store,
        _guard: guard,
    }
}

/// Recorded spans and events; see [`tracing_capture`].
pub struct TracingCapture {
    store: Shared,
    _guard: DefaultGuard,
}

impl TracingCapture {
    fn store(&self) -> std::sync::MutexGuard<'_, Store> {
        self.store
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Every span created so far, in creation order, with its latest field values.
    #[must_use]
    pub fn spans(&self) -> Vec<CapturedSpan> {
        self.store().spans.clone()
    }

    /// Spans with the given name.
    #[must_use]
    pub fn spans_named(&self, name: &str) -> Vec<CapturedSpan> {
        self.spans()
            .into_iter()
            .filter(|s| s.name == name)
            .collect()
    }

    /// The last span with the given name.
    #[must_use]
    pub fn span(&self, name: &str) -> Option<CapturedSpan> {
        self.spans_named(name).pop()
    }

    /// Every event so far.
    #[must_use]
    pub fn events(&self) -> Vec<CapturedEvent> {
        self.store().events.clone()
    }

    /// Events whose message or any field value contains `needle`.
    #[must_use]
    pub fn events_containing(&self, needle: &str) -> Vec<CapturedEvent> {
        self.events()
            .into_iter()
            .filter(|e| e.message.contains(needle) || e.fields.values().any(|v| v.contains(needle)))
            .collect()
    }

    /// Events that carry a field named `name`.
    #[must_use]
    pub fn events_with_field(&self, name: &str) -> Vec<CapturedEvent> {
        self.events()
            .into_iter()
            .filter(|e| e.fields.contains_key(name))
            .collect()
    }

    /// Assert that no span field or event field/message contains `needle` (secret leak check).
    ///
    /// # Panics
    /// When found.
    pub fn assert_absent(&self, needle: &str) {
        for s in self.spans() {
            for (k, v) in &s.fields {
                assert!(
                    !v.contains(needle),
                    "span {} field {k} leaks {needle:?}",
                    s.name
                );
            }
        }
        let leaks = self.events_containing(needle);
        assert!(leaks.is_empty(), "events leak {needle:?}: {leaks:?}");
    }

    /// Forget everything recorded so far.
    pub fn clear(&self) {
        let mut st = self.store();
        st.spans.clear();
        st.events.clear();
    }
}

impl fmt::Debug for TracingCapture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let st = self.store();
        f.debug_struct("TracingCapture")
            .field("spans", &st.spans.len())
            .field("events", &st.events.len())
            .finish_non_exhaustive()
    }
}

struct Recorder {
    store: Shared,
}

#[derive(Default)]
struct Fields {
    message: String,
    fields: BTreeMap<String, String>,
}

impl Visit for Fields {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            value.clone_into(&mut self.message);
        } else {
            self.fields
                .insert(field.name().to_owned(), value.to_owned());
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        let mut s = String::new();
        let _ = write!(s, "{value:?}");
        if field.name() == "message" {
            self.message = s;
        } else {
            self.fields.insert(field.name().to_owned(), s);
        }
    }
}

impl<S> Layer<S> for Recorder
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_new_span(&self, attrs: &Attributes<'_>, id: &Id, _ctx: Context<'_, S>) {
        let mut v = Fields::default();
        attrs.record(&mut v);
        let meta = attrs.metadata();
        let mut st = self
            .store
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let idx = st.spans.len();
        st.spans.push(CapturedSpan {
            name: meta.name().to_owned(),
            target: meta.target().to_owned(),
            level: *meta.level(),
            fields: v.fields,
        });
        st.open.insert(id.into_u64(), idx);
    }

    fn on_record(&self, id: &Id, values: &Record<'_>, _ctx: Context<'_, S>) {
        let mut v = Fields::default();
        values.record(&mut v);
        let mut st = self
            .store
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(&idx) = st.open.get(&id.into_u64())
            && let Some(span) = st.spans.get_mut(idx)
        {
            span.fields.extend(v.fields);
        }
    }

    fn on_close(&self, id: Id, _ctx: Context<'_, S>) {
        self.store
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .open
            .remove(&id.into_u64());
    }

    fn on_event(&self, event: &Event<'_>, ctx: Context<'_, S>) {
        let mut v = Fields::default();
        event.record(&mut v);
        let meta = event.metadata();
        let span = ctx.event_span(event).map(|s| s.name().to_owned());
        self.store
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .events
            .push(CapturedEvent {
                level: *meta.level(),
                target: meta.target().to_owned(),
                message: v.message,
                fields: v.fields,
                span,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_spans_fields_and_events() {
        let cap = tracing_capture();
        let span = tracing::info_span!(
            "events.publish",
            messaging.system = "memory",
            later = tracing::field::Empty
        );
        {
            let _e = span.enter();
            tracing::warn!(attempt = 2, "retrying");
        }
        span.record("later", "yes");
        let s = cap.span("events.publish").unwrap();
        assert_eq!(s.field("messaging.system"), Some("memory"));
        assert_eq!(s.field("later"), Some("yes"));
        let e = &cap.events()[0];
        assert_eq!(e.message, "retrying");
        assert_eq!(e.fields["attempt"], "2");
        assert_eq!(e.span.as_deref(), Some("events.publish"));
        assert_eq!(e.level, Level::WARN);
        cap.assert_absent("hunter2");
    }
}
