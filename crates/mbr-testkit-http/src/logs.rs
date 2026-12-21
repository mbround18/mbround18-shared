//! Capture `tracing` events on the current thread and assert on them.

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};
use std::sync::{Arc, Mutex};

use tracing::field::{Field, Visit};
use tracing::subscriber::DefaultGuard;
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::{Context, SubscriberExt as _};
use tracing_subscriber::registry::Registry;

/// One recorded `tracing` event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturedEvent {
    /// Event level.
    pub level: Level,
    /// Event target (module path by default).
    pub target: String,
    /// The `message` field, or empty.
    pub message: String,
    /// Every other field, rendered with `Display` for strings and `Debug` otherwise.
    pub fields: BTreeMap<String, String>,
}

type Events = Arc<Mutex<Vec<CapturedEvent>>>;

/// Start recording events emitted **on the current thread** until the returned guard is dropped.
///
/// The recorder is installed with `tracing::subscriber::set_default`, so it sees nothing from
/// other threads: use `#[tokio::test]` (current-thread flavour) or wrap spawned tasks in
/// `tracing::subscriber::with_default`.
///
/// ```
/// use mbr_testkit_http::capture_logs;
/// let logs = capture_logs();
/// tracing::error!(error.kind = "io", "disk on fire");
/// logs.assert_once(tracing::Level::ERROR, "disk on fire");
/// assert_eq!(logs.find(tracing::Level::ERROR, "fire").unwrap().fields["error.kind"], "io");
/// ```
#[must_use = "recording stops when the LogCapture is dropped"]
pub fn capture_logs() -> LogCapture {
    let events: Events = Arc::default();
    let subscriber = Registry::default().with(Recorder {
        events: Arc::clone(&events),
    });
    keep_callsites_interested();
    let guard = tracing::subscriber::set_default(subscriber);
    LogCapture {
        events,
        _guard: guard,
    }
}

/// Recorded events; see [`capture_logs`].
#[derive(Debug)]
pub struct LogCapture {
    events: Events,
    _guard: DefaultGuard,
}

impl LogCapture {
    /// Every event recorded so far, in order.
    #[must_use]
    pub fn events(&self) -> Vec<CapturedEvent> {
        self.events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Number of events at exactly `level`.
    #[must_use]
    pub fn count(&self, level: Level) -> usize {
        self.events().iter().filter(|e| e.level == level).count()
    }

    /// First event at `level` whose message or any field value contains `needle`.
    #[must_use]
    pub fn find(&self, level: Level, needle: &str) -> Option<CapturedEvent> {
        self.events()
            .into_iter()
            .find(|e| e.level == level && e.matches(needle))
    }

    /// Assert exactly one event at `level` matches `needle`.
    ///
    /// # Panics
    /// Listing every captured event when zero or several match.
    pub fn assert_once(&self, level: Level, needle: &str) {
        let events = self.events();
        let matches = events
            .iter()
            .filter(|e| e.level == level && e.matches(needle))
            .count();
        assert!(
            matches == 1,
            "expected exactly one {level} event matching {needle:?}, found {matches}\n{}",
            render(&events)
        );
    }

    /// Assert no event at any level mentions `needle` in its message or fields.
    ///
    /// # Panics
    /// Listing every captured event when one matches.
    pub fn assert_absent(&self, needle: &str) {
        let events = self.events();
        let found = events.iter().filter(|e| e.matches(needle)).count();
        assert!(
            found == 0,
            "expected no event mentioning {needle:?}, found {found}\n{}",
            render(&events)
        );
    }
}

impl CapturedEvent {
    fn matches(&self, needle: &str) -> bool {
        self.message.contains(needle) || self.fields.values().any(|v| v.contains(needle))
    }
}

fn render(events: &[CapturedEvent]) -> String {
    if events.is_empty() {
        return "captured events: (none)".to_owned();
    }
    let mut out = String::from("captured events:");
    for e in events {
        let _ = write!(
            out,
            "\n  {} {} {:?} {:?}",
            e.level, e.target, e.message, e.fields
        );
    }
    out
}

struct Recorder {
    events: Events,
}

impl<S: Subscriber> Layer<S> for Recorder {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let mut visitor = Visitor::default();
        event.record(&mut visitor);
        let meta = event.metadata();
        self.events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(CapturedEvent {
                level: *meta.level(),
                target: meta.target().to_owned(),
                message: visitor.message,
                fields: visitor.fields,
            });
    }
}

#[derive(Default)]
struct Visitor {
    message: String,
    fields: BTreeMap<String, String>,
}

impl Visitor {
    fn put(&mut self, field: &Field, value: String) {
        if field.name() == "message" {
            self.message = value;
        } else {
            self.fields.insert(field.name().to_owned(), value);
        }
    }
}

impl Visit for Visitor {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.put(field, value.to_owned());
    }
    fn record_error(&mut self, field: &Field, value: &(dyn std::error::Error + 'static)) {
        self.put(field, value.to_string());
    }
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.put(field, format!("{value:?}"));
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
