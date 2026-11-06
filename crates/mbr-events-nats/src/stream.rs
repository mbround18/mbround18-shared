//! [`StreamSpec`] and [`ensure_stream`]: idempotent `JetStream` stream provisioning (R5).

use std::time::Duration;

use async_nats::jetstream::Context;
use async_nats::jetstream::stream::{Config, RetentionPolicy, StorageType};
use mbr_events_core::subject::{dead_letter_subject, matches, validate_filter};
use mbr_events_core::{EventsError, Result};
use serde::Deserialize;
use tracing::info;

use crate::error;

/// `JetStream` stream info as the server reports it.
pub type StreamInfo = async_nats::jetstream::stream::Info;

/// Default duplicate-detection window.
pub const DEFAULT_DUPLICATE_WINDOW: Duration = Duration::from_secs(120);

/// How a stream keeps messages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Retention {
    /// Keep until `max_age`/`max_bytes`/`max_messages` evict (default).
    #[default]
    Limits,
    /// Delete once every consumer with interest acked.
    Interest,
    /// Delete once any consumer acked (exactly one consumer per subject).
    WorkQueue,
}

/// Where a stream stores messages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Storage {
    /// Durable file storage (default).
    #[default]
    File,
    /// Memory only.
    Memory,
}

/// The stream a service expects to exist. Fields `ensure_stream` can change in place are
/// documented as such; the rest conflict when they differ.
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StreamSpec {
    /// Stream name (never changed).
    pub name: String,
    /// Subjects it captures; `ensure_stream` only ever widens this set.
    pub subjects: Vec<String>,
    /// Never changed after creation.
    pub retention: Retention,
    /// Never changed after creation.
    pub storage: Storage,
    /// Updated in place. `None` keeps messages forever.
    pub max_age: Option<Duration>,
    /// Updated in place. `None` is unlimited.
    pub max_bytes: Option<i64>,
    /// Updated in place. `None` is unlimited.
    pub max_messages: Option<i64>,
    /// Updated in place.
    pub duplicate_window: Duration,
    /// Updated in place.
    pub description: Option<String>,
    /// May grow, never shrink.
    pub num_replicas: usize,
    /// Also capture `<subject>.dead` for every subject (default `true`).
    pub dead_letter: bool,
}

impl Default for StreamSpec {
    fn default() -> Self {
        Self {
            name: String::new(),
            subjects: Vec::new(),
            retention: Retention::Limits,
            storage: Storage::File,
            max_age: None,
            max_bytes: None,
            max_messages: None,
            duplicate_window: DEFAULT_DUPLICATE_WINDOW,
            description: None,
            num_replicas: 1,
            dead_letter: true,
        }
    }
}

impl StreamSpec {
    /// A spec for `name` capturing `subjects`, with every other field at its default.
    #[must_use]
    pub fn new(
        name: impl Into<String>,
        subjects: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            name: name.into(),
            subjects: subjects.into_iter().map(Into::into).collect(),
            ..Self::default()
        }
    }

    /// Set `max_age`.
    #[must_use]
    pub const fn max_age(mut self, d: Duration) -> Self {
        self.max_age = Some(d);
        self
    }

    /// Set `retention`.
    #[must_use]
    pub const fn retention(mut self, r: Retention) -> Self {
        self.retention = r;
        self
    }

    /// Set `storage`.
    #[must_use]
    pub const fn storage(mut self, s: Storage) -> Self {
        self.storage = s;
        self
    }

    /// Set `num_replicas`.
    #[must_use]
    pub const fn replicas(mut self, n: usize) -> Self {
        self.num_replicas = n;
        self
    }

    /// Set `description`.
    #[must_use]
    pub fn description(mut self, d: impl Into<String>) -> Self {
        self.description = Some(d.into());
        self
    }

    /// Disable dead-letter subject coverage.
    #[must_use]
    pub const fn without_dead_letter(mut self) -> Self {
        self.dead_letter = false;
        self
    }

    /// The dead-letter subjects implied by `subjects` (empty when `dead_letter` is off).
    #[must_use]
    pub fn dead_letter_subjects(&self) -> Vec<String> {
        if !self.dead_letter {
            return Vec::new();
        }
        self.subjects
            .iter()
            .map(|s| dead_letter_subject(s))
            .collect()
    }

    /// `subjects` plus the dead-letter subjects not already covered by one of them.
    #[must_use]
    pub fn all_subjects(&self) -> Vec<String> {
        let mut all = self.subjects.clone();
        for dl in self.dead_letter_subjects() {
            if !all.iter().any(|s| covers(s, &dl)) {
                all.push(dl);
            }
        }
        all
    }

    /// Check the spec itself (name, subjects, replicas).
    ///
    /// # Errors
    /// `Config` for an empty name or replica count, `Subject` for a bad filter.
    pub fn validate(&self) -> Result<()> {
        if self.name.is_empty() || self.name.contains(['.', ' ', '*', '>']) {
            return Err(EventsError::config(
                "stream name must be non-empty without . * > or spaces",
            ));
        }
        if self.subjects.is_empty() {
            return Err(EventsError::config("stream spec has no subjects"));
        }
        for s in &self.subjects {
            validate_filter(s)?;
        }
        if self.num_replicas == 0 {
            return Err(EventsError::config("num_replicas must be at least 1"));
        }
        if self.duplicate_window.is_zero() {
            return Err(EventsError::config("duplicate_window must be positive"));
        }
        Ok(())
    }

    fn to_config(&self) -> Config {
        Config {
            name: self.name.clone(),
            subjects: self.all_subjects(),
            retention: match self.retention {
                Retention::Limits => RetentionPolicy::Limits,
                Retention::Interest => RetentionPolicy::Interest,
                Retention::WorkQueue => RetentionPolicy::WorkQueue,
            },
            storage: match self.storage {
                Storage::File => StorageType::File,
                Storage::Memory => StorageType::Memory,
            },
            max_age: self.max_age.unwrap_or(Duration::ZERO),
            max_bytes: self.max_bytes.unwrap_or(-1),
            max_messages: self.max_messages.unwrap_or(-1),
            duplicate_window: self.duplicate_window,
            description: self.description.clone(),
            num_replicas: self.num_replicas,
            ..Config::default()
        }
    }
}

/// Whether filter `pattern` (which may be a wildcard) accepts every subject `other` accepts.
///
/// Exact for literal `other`; for wildcard `other` it checks that `pattern` matches `other`
/// token-for-token with wildcards treated as literals, which is sufficient for the
/// "already covered" test.
#[must_use]
pub fn covers(pattern: &str, other: &str) -> bool {
    if pattern == other {
        return true;
    }
    if !other.contains(['*', '>']) {
        return matches(pattern, other);
    }
    let mut p = pattern.split('.');
    let mut o = other.split('.');
    loop {
        match (p.next(), o.next()) {
            (None, None) | (Some(">"), Some(_)) => return true,
            (Some("*"), Some(t)) if t != ">" => {}
            (Some(a), Some(b)) if a == b => {}
            _ => return false,
        }
    }
}

/// Create or reconcile `spec` on `js` and return the resulting stream.
///
/// Missing stream: created with `spec` plus dead-letter subjects. Existing stream: subjects
/// are widened to the union, `max_age`/`max_bytes`/`max_messages`/`duplicate_window`/
/// `description` are updated in place, and `storage`/`retention`/a replica decrease yield
/// `StreamConflict`.
///
/// # Errors
/// `StreamConflict` as described, `Config` for invalid specs or `JetStream` rejections,
/// `Unavailable`/`Timeout` for transport failures.
pub async fn ensure_stream(js: &Context, spec: &StreamSpec) -> Result<StreamInfo> {
    spec.validate()?;
    let mut wanted = spec.to_config();
    match js.get_stream(&spec.name).await {
        Ok(mut existing) => {
            let current = existing
                .info()
                .await
                .map_err(|e| error::transport("stream info", &e))?
                .config
                .clone();
            check_immutable(&spec.name, &current, &wanted)?;
            let mut subjects = current.subjects.clone();
            for s in &wanted.subjects {
                if !subjects.iter().any(|have| covers(have, s)) {
                    subjects.push(s.clone());
                }
            }
            let changed = subjects != current.subjects
                || current.max_age != wanted.max_age
                || current.max_bytes != wanted.max_bytes
                || current.max_messages != wanted.max_messages
                || current.duplicate_window != wanted.duplicate_window
                || current.description != wanted.description
                || current.num_replicas != wanted.num_replicas;
            if !changed {
                return existing
                    .info()
                    .await
                    .cloned()
                    .map_err(|e| error::transport("stream info", &e));
            }
            let mut next = current;
            next.subjects = subjects;
            next.max_age = wanted.max_age;
            next.max_bytes = wanted.max_bytes;
            next.max_messages = wanted.max_messages;
            next.duplicate_window = wanted.duplicate_window;
            next.description = wanted.description.take();
            next.num_replicas = wanted.num_replicas;
            info!(stream = %spec.name, subjects = next.subjects.len(), "updating jetstream stream");
            js.update_stream(&next)
                .await
                .map_err(|e| error::create_stream(&e, &spec.name))
        }
        Err(e) if error::is_stream_not_found(&e) => {
            info!(stream = %spec.name, subjects = wanted.subjects.len(), "creating jetstream stream");
            let mut stream = js
                .create_stream(wanted)
                .await
                .map_err(|e| error::create_stream(&e, &spec.name))?;
            stream
                .info()
                .await
                .cloned()
                .map_err(|e| error::transport("stream info", &e))
        }
        Err(e) => Err(error::get_stream(&e, &spec.name)),
    }
}

fn check_immutable(name: &str, current: &Config, wanted: &Config) -> Result<()> {
    let conflict = |field: &'static str| EventsError::StreamConflict {
        name: name.to_owned(),
        field,
    };
    if current.storage != wanted.storage {
        return Err(conflict("storage"));
    }
    if current.retention != wanted.retention {
        return Err(conflict("retention"));
    }
    if wanted.num_replicas < current.num_replicas {
        return Err(conflict("num_replicas"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_literals_and_wildcards() {
        assert!(covers("orders.>", "orders.created"));
        assert!(covers("orders.>", "orders.created.dead"));
        assert!(covers("orders.>", "orders.*.dead"));
        assert!(covers("orders.*", "orders.created"));
        assert!(!covers("orders.*", "orders.created.dead"));
        assert!(!covers("orders.*", "orders.>"));
        assert!(covers("a.b", "a.b"));
        assert!(!covers("a.b", "a.c"));
        assert!(covers(">", "anything.at.all"));
    }

    #[test]
    fn dead_letter_subjects_are_added_unless_covered() {
        let spec = StreamSpec::new("ORDERS", ["orders.created", "orders.>"]);
        let all = spec.all_subjects();
        // `orders.>` already covers both `.dead` subjects.
        assert_eq!(all, ["orders.created", "orders.>"]);

        let spec = StreamSpec::new("ORDERS", ["orders.created"]);
        assert_eq!(
            spec.all_subjects(),
            ["orders.created", "orders.created.dead"]
        );

        let spec = StreamSpec::new("ORDERS", ["orders.created"]).without_dead_letter();
        assert_eq!(spec.all_subjects(), ["orders.created"]);
    }

    #[test]
    fn spec_validation() {
        assert!(StreamSpec::new("", ["a"]).validate().is_err());
        assert!(StreamSpec::new("A.B", ["a"]).validate().is_err());
        assert!(
            StreamSpec::new("A", Vec::<String>::new())
                .validate()
                .is_err()
        );
        assert!(StreamSpec::new("A", ["a"]).replicas(0).validate().is_err());
        assert!(StreamSpec::new("A", ["a.>"]).validate().is_ok());
    }

    #[test]
    fn immutable_fields_conflict() {
        let spec = StreamSpec::new("A", ["a"]);
        let want = spec.to_config();
        let mut cur = want.clone();
        assert!(check_immutable("A", &cur, &want).is_ok());
        cur.storage = StorageType::Memory;
        assert!(matches!(
            check_immutable("A", &cur, &want),
            Err(EventsError::StreamConflict {
                field: "storage",
                ..
            })
        ));
        cur = want.clone();
        cur.retention = RetentionPolicy::WorkQueue;
        assert!(matches!(
            check_immutable("A", &cur, &want),
            Err(EventsError::StreamConflict {
                field: "retention",
                ..
            })
        ));
        cur = want.clone();
        cur.num_replicas = 3;
        assert!(matches!(
            check_immutable("A", &cur, &want),
            Err(EventsError::StreamConflict {
                field: "num_replicas",
                ..
            })
        ));
    }

    #[test]
    fn config_maps_defaults() {
        let c = StreamSpec::new("A", ["a"])
            .max_age(Duration::from_secs(60))
            .to_config();
        assert_eq!(c.max_age, Duration::from_secs(60));
        assert_eq!(c.max_bytes, -1);
        assert_eq!(c.max_messages, -1);
        assert_eq!(c.duplicate_window, DEFAULT_DUPLICATE_WINDOW);
        assert_eq!(c.storage, StorageType::File);
    }
}
