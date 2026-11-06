//! Record `tracing` spans and events on the current thread, to assert that an adapter's
//! telemetry never carries a token.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex, OnceLock};

use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id};
use tracing::subscriber::DefaultGuard;
use tracing::{Event, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::{Context, SubscriberExt as _};
use tracing_subscriber::registry::Registry;

/// One recorded span (at creation) or event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Captured {
    /// Span name or event `message`.
    pub name: String,
    /// `tracing` target.
    pub target: String,
    /// Fields rendered with `Display` for strings and `Debug` otherwise.
    pub fields: BTreeMap<String, String>,
    /// `true` for spans, `false` for events.
    pub is_span: bool,
}

type Records = Arc<Mutex<Vec<Captured>>>;

thread_local! {
    /// The capture active on this thread, if any.
    static ACTIVE: RefCell<Option<Records>> = const { RefCell::new(None) };
}

/// Install the routing subscriber globally, once. Returns `false` if another global subscriber
/// was already set (then recording falls back to a thread-scoped subscriber).
fn install_global() -> bool {
    static INSTALLED: OnceLock<bool> = OnceLock::new();
    *INSTALLED.get_or_init(|| {
        tracing::subscriber::set_global_default(Registry::default().with(Recorder)).is_ok()
    })
}

/// Recorded spans and events; see [`capture_spans`].
#[derive(Debug)]
pub struct SpanCapture {
    records: Records,
    _guard: Option<DefaultGuard>,
}

impl Drop for SpanCapture {
    fn drop(&mut self) {
        ACTIVE.with(|a| *a.borrow_mut() = None);
    }
}

impl SpanCapture {
    /// Everything recorded so far.
    #[must_use]
    pub fn all(&self) -> Vec<Captured> {
        self.records
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Spans with `name`.
    #[must_use]
    pub fn spans_named(&self, name: &str) -> Vec<Captured> {
        self.all()
            .into_iter()
            .filter(|c| c.is_span && c.name == name)
            .collect()
    }

    /// Every record whose name, target or any field value contains `needle`.
    #[must_use]
    pub fn containing(&self, needle: &str) -> Vec<Captured> {
        self.all()
            .into_iter()
            .filter(|c| {
                c.name.contains(needle)
                    || c.target.contains(needle)
                    || c.fields.values().any(|v| v.contains(needle))
            })
            .collect()
    }

    /// Panic if `secret` appears anywhere in the recorded telemetry.
    ///
    /// # Panics
    /// When a span field or event mentions `secret`.
    pub fn assert_absent(&self, secret: &str) {
        let hits = self.containing(secret);
        assert!(
            hits.is_empty(),
            "telemetry leaked a secret ({} chars): {hits:#?}",
            secret.len()
        );
    }
}

/// Start recording spans and events emitted **on the current thread** until the returned
/// guard drops.
///
/// The first call installs one process-wide subscriber that routes to a thread-local recorder,
/// so parallel tests never race on `tracing`'s callsite-interest cache. If the test binary has
/// already set its own global subscriber, recording falls back to a thread-scoped subscriber
/// via `tracing::subscriber::set_default`.
///
/// Either way, use a current-thread `#[tokio::test]`: spawned tasks on other threads are not
/// seen.
#[must_use = "recording stops when the SpanCapture is dropped"]
pub fn capture_spans() -> SpanCapture {
    let records: Records = Arc::default();
    ACTIVE.with(|a| *a.borrow_mut() = Some(Arc::clone(&records)));
    let guard = if install_global() {
        None
    } else {
        Some(tracing::subscriber::set_default(
            Registry::default().with(Recorder),
        ))
    };
    SpanCapture {
        records,
        _guard: guard,
    }
}

struct Recorder;

impl Recorder {
    fn push(c: Captured) {
        ACTIVE.with(|a| {
            if let Some(records) = a.borrow().as_ref() {
                records
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(c);
            }
        });
    }
}

impl<S: Subscriber> Layer<S> for Recorder {
    fn on_new_span(&self, attrs: &Attributes<'_>, _id: &Id, _ctx: Context<'_, S>) {
        let mut v = FieldVisitor::default();
        attrs.record(&mut v);
        Self::push(Captured {
            name: attrs.metadata().name().to_owned(),
            target: attrs.metadata().target().to_owned(),
            fields: v.fields,
            is_span: true,
        });
    }

    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let mut v = FieldVisitor::default();
        event.record(&mut v);
        Self::push(Captured {
            name: v.message,
            target: event.metadata().target().to_owned(),
            fields: v.fields,
            is_span: false,
        });
    }
}

#[derive(Default)]
struct FieldVisitor {
    message: String,
    fields: BTreeMap<String, String>,
}

impl Visit for FieldVisitor {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            value.clone_into(&mut self.message);
        } else {
            self.fields
                .insert(field.name().to_owned(), value.to_owned());
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        let mut s = String::new();
        let _ = write!(s, "{value:?}");
        if field.name() == "message" {
            self.message = s;
        } else {
            self.fields.insert(field.name().to_owned(), s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_spans_and_events() {
        let capture = capture_spans();
        let span = tracing::info_span!("auth.exchange", auth.provider = "fake", auth.issuer = %"https://idp.test");
        let _e = span.enter();
        tracing::debug!(target: "mbr_auth", code = "x", "inside");
        let spans = capture.spans_named("auth.exchange");
        assert_eq!(spans.len(), 1, "{:#?}", capture.all());
        assert_eq!(spans[0].fields["auth.provider"], "fake");
        assert_eq!(spans[0].fields["auth.issuer"], "https://idp.test");
        assert_eq!(capture.containing("inside").len(), 1);
        capture.assert_absent("secret-value");
    }
}
