//! [`ConsumerSpec`]: the durable consumer definition and its `NATS_CONSUMER_*` overlay.

use std::time::Duration;

use mbr_config::{Lookup, ProcessEnv};

use crate::backoff::Backoff;
use crate::error::{EventsError, Result};
use crate::ports::SubscribeSpec;

/// Default `max_deliver`.
pub const DEFAULT_MAX_DELIVER: u32 = 5;
/// Default `ack_wait`.
pub const DEFAULT_ACK_WAIT: Duration = Duration::from_secs(30);
/// Default `batch_size`.
pub const DEFAULT_BATCH_SIZE: u32 = 32;
/// Default fetch `expires`.
pub const DEFAULT_EXPIRES: Duration = Duration::from_secs(5);
/// Default `concurrency`.
pub const DEFAULT_CONCURRENCY: usize = 1;
/// Default `drain_timeout`.
pub const DEFAULT_DRAIN_TIMEOUT: Duration = Duration::from_secs(5);
/// Default environment prefix for [`ConsumerSpecBuilder::from_env`].
pub const DEFAULT_ENV_PREFIX: &str = "NATS_CONSUMER";

/// A durable consumer definition.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ConsumerSpec {
    /// Stream to consume from.
    pub stream: String,
    /// Durable consumer name (also the readiness flag suffix).
    pub durable: String,
    /// Subject filters; empty means every subject of the stream.
    pub filter_subjects: Vec<String>,
    /// Deliveries after which a retry is dead-lettered instead.
    pub max_deliver: u32,
    /// Time the broker waits for an ack before redelivering.
    pub ack_wait: Duration,
    /// Retry delays for `Retry(None)` / `HandlerError::Retry`.
    pub backoff: Backoff,
    /// Messages per fetch.
    pub batch_size: u32,
    /// How long a fetch waits for messages.
    pub expires: Duration,
    /// Handlers running at once.
    pub concurrency: usize,
    /// Publish a `<subject>.dead` copy before terminating a delivery.
    pub dead_letter: bool,
    /// How long `run` waits for in-flight handlers on shutdown.
    pub drain_timeout: Duration,
}

impl ConsumerSpec {
    /// Start a spec; `stream` and `durable` are the only required fields.
    pub fn builder(stream: impl Into<String>, durable: impl Into<String>) -> ConsumerSpecBuilder {
        ConsumerSpecBuilder {
            spec: Self {
                stream: stream.into(),
                durable: durable.into(),
                filter_subjects: Vec::new(),
                max_deliver: DEFAULT_MAX_DELIVER,
                ack_wait: DEFAULT_ACK_WAIT,
                backoff: Backoff::default(),
                batch_size: DEFAULT_BATCH_SIZE,
                expires: DEFAULT_EXPIRES,
                concurrency: DEFAULT_CONCURRENCY,
                dead_letter: true,
                drain_timeout: DEFAULT_DRAIN_TIMEOUT,
            },
            error: None,
        }
    }

    /// The transport-level subscription this consumer needs.
    #[must_use]
    pub fn subscribe_spec(&self) -> SubscribeSpec {
        let mut s = SubscribeSpec::new(self.stream.clone(), self.durable.clone())
            .max_deliver(self.max_deliver)
            .ack_wait(self.ack_wait)
            .backoff(self.backoff.clone())
            .batch_size(self.batch_size)
            .expires(self.expires);
        for f in &self.filter_subjects {
            s = s.filter(f.clone());
        }
        s
    }

    /// Readiness flag name: `consumer:<durable>`.
    #[must_use]
    pub fn flag_name(&self) -> String {
        format!("consumer:{}", self.durable)
    }

    /// Check the spec.
    ///
    /// # Errors
    /// `Config` for zero `max_deliver`/`batch_size`/`concurrency` or an `ack_wait` of zero;
    /// `Subject` for an invalid filter (via [`SubscribeSpec::validate`]).
    pub fn validate(&self) -> Result<()> {
        if self.max_deliver == 0 {
            return Err(EventsError::config(
                "consumer max_deliver must be at least 1",
            ));
        }
        if self.batch_size == 0 {
            return Err(EventsError::config(
                "consumer batch_size must be at least 1",
            ));
        }
        if self.concurrency == 0 {
            return Err(EventsError::config(
                "consumer concurrency must be at least 1",
            ));
        }
        if self.ack_wait.is_zero() {
            return Err(EventsError::config("consumer ack_wait must be positive"));
        }
        self.subscribe_spec().validate()
    }
}

/// Builder for [`ConsumerSpec`]. Environment overlay errors surface from
/// [`ConsumerSpecBuilder::finish`].
#[derive(Debug)]
pub struct ConsumerSpecBuilder {
    spec: ConsumerSpec,
    error: Option<EventsError>,
}

impl ConsumerSpecBuilder {
    /// Replace the subject filters.
    #[must_use]
    pub fn filter_subjects<I, S>(mut self, subjects: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.spec.filter_subjects = subjects.into_iter().map(Into::into).collect();
        self
    }

    /// Add one subject filter.
    #[must_use]
    pub fn filter(mut self, subject: impl Into<String>) -> Self {
        self.spec.filter_subjects.push(subject.into());
        self
    }

    /// Set `max_deliver`.
    #[must_use]
    pub const fn max_deliver(mut self, n: u32) -> Self {
        self.spec.max_deliver = n;
        self
    }

    /// Set `ack_wait`.
    #[must_use]
    pub const fn ack_wait(mut self, d: Duration) -> Self {
        self.spec.ack_wait = d;
        self
    }

    /// Set the retry table.
    #[must_use]
    pub fn backoff(mut self, b: Backoff) -> Self {
        self.spec.backoff = b;
        self
    }

    /// Set `batch_size`.
    #[must_use]
    pub const fn batch_size(mut self, n: u32) -> Self {
        self.spec.batch_size = n;
        self
    }

    /// Set fetch `expires`.
    #[must_use]
    pub const fn expires(mut self, d: Duration) -> Self {
        self.spec.expires = d;
        self
    }

    /// Set `concurrency`.
    #[must_use]
    pub const fn concurrency(mut self, n: usize) -> Self {
        self.spec.concurrency = n;
        self
    }

    /// Enable or disable dead-lettering.
    #[must_use]
    pub const fn dead_letter(mut self, yes: bool) -> Self {
        self.spec.dead_letter = yes;
        self
    }

    /// Set `drain_timeout`.
    #[must_use]
    pub const fn drain_timeout(mut self, d: Duration) -> Self {
        self.spec.drain_timeout = d;
        self
    }

    /// Overlay `NATS_CONSUMER_*` from the process environment.
    #[must_use]
    pub fn from_env(self) -> Self {
        self.from_env_prefixed(DEFAULT_ENV_PREFIX)
    }

    /// Overlay `<prefix>_*` from the process environment.
    #[must_use]
    pub fn from_env_prefixed(self, prefix: &str) -> Self {
        self.from_lookup(prefix, &ProcessEnv)
    }

    /// Overlay `<prefix>_MAX_DELIVER`, `_ACK_WAIT`, `_BACKOFF` (comma list of humantime
    /// durations), `_BATCH_SIZE`, `_EXPIRES`, `_CONCURRENCY`, `_DEAD_LETTER`, `_DRAIN_TIMEOUT`
    /// from `lookup`. Unset keys keep the builder's value; the first unparsable key fails
    /// [`Self::finish`].
    #[must_use]
    pub fn from_lookup(mut self, prefix: &str, lookup: &impl Lookup) -> Self {
        if self.error.is_some() {
            return self;
        }
        if let Err(e) = self.overlay(prefix, lookup) {
            self.error = Some(e);
        }
        self
    }

    fn overlay(&mut self, prefix: &str, lookup: &impl Lookup) -> Result<()> {
        let key = |suffix: &str| format!("{prefix}_{suffix}");
        if let Some(v) = lookup.get(&key("MAX_DELIVER")) {
            self.spec.max_deliver = parse_u32(&key("MAX_DELIVER"), &v)?;
        }
        if let Some(v) = lookup.get(&key("ACK_WAIT")) {
            self.spec.ack_wait = parse_duration(&key("ACK_WAIT"), &v)?;
        }
        if let Some(v) = lookup.get(&key("BACKOFF")) {
            self.spec.backoff = v
                .parse::<Backoff>()
                .map_err(|_| bad(&key("BACKOFF"), "a comma list of durations like 1s,5s,30s"))?;
        }
        if let Some(v) = lookup.get(&key("BATCH_SIZE")) {
            self.spec.batch_size = parse_u32(&key("BATCH_SIZE"), &v)?;
        }
        if let Some(v) = lookup.get(&key("EXPIRES")) {
            self.spec.expires = parse_duration(&key("EXPIRES"), &v)?;
        }
        if let Some(v) = lookup.get(&key("CONCURRENCY")) {
            self.spec.concurrency = parse_u32(&key("CONCURRENCY"), &v)? as usize;
        }
        if let Some(v) = lookup.get(&key("DEAD_LETTER")) {
            self.spec.dead_letter = parse_bool(&key("DEAD_LETTER"), &v)?;
        }
        if let Some(v) = lookup.get(&key("DRAIN_TIMEOUT")) {
            self.spec.drain_timeout = parse_duration(&key("DRAIN_TIMEOUT"), &v)?;
        }
        Ok(())
    }

    /// Validate and return the spec.
    ///
    /// # Errors
    /// The first environment overlay error, else [`ConsumerSpec::validate`].
    pub fn finish(self) -> Result<ConsumerSpec> {
        if let Some(e) = self.error {
            return Err(e);
        }
        self.spec.validate()?;
        Ok(self.spec)
    }
}

fn bad(name: &str, expected: &str) -> EventsError {
    EventsError::config(format!("{name} must be {expected}"))
}

fn parse_u32(name: &str, v: &str) -> Result<u32> {
    v.trim()
        .parse::<u32>()
        .map_err(|_| bad(name, "a whole number"))
}

fn parse_duration(name: &str, v: &str) -> Result<Duration> {
    mbr_config::types::duration::parse(v).map_err(|_| bad(name, "a duration like 5s or 2m"))
}

fn parse_bool(name: &str, v: &str) -> Result<bool> {
    match v.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Ok(true),
        "false" | "0" | "no" | "off" => Ok(false),
        _ => Err(bad(name, "true or false")),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn defaults_match_data_model() {
        let s = ConsumerSpec::builder("ORDERS", "mailer").finish().unwrap();
        assert_eq!(s.stream, "ORDERS");
        assert_eq!(s.durable, "mailer");
        assert_eq!(s.filter_subjects, Vec::<String>::new());
        assert_eq!(s.max_deliver, 5);
        assert_eq!(s.ack_wait, Duration::from_secs(30));
        assert_eq!(s.backoff, Backoff::default());
        assert_eq!(s.batch_size, 32);
        assert_eq!(s.expires, Duration::from_secs(5));
        assert_eq!(s.concurrency, 1);
        assert!(s.dead_letter);
        assert_eq!(s.drain_timeout, Duration::from_secs(5));
        assert_eq!(s.flag_name(), "consumer:mailer");
    }

    #[test]
    fn subscribe_spec_carries_everything_relevant() {
        let s = ConsumerSpec::builder("ORDERS", "mailer")
            .filter_subjects(["orders.placed", "orders.*.retry"])
            .max_deliver(3)
            .ack_wait(Duration::from_secs(1))
            .batch_size(4)
            .expires(Duration::from_millis(200))
            .finish()
            .unwrap();
        let sub = s.subscribe_spec();
        assert_eq!(sub.stream, "ORDERS");
        assert_eq!(sub.durable, "mailer");
        assert_eq!(sub.filter_subjects, vec!["orders.placed", "orders.*.retry"]);
        assert_eq!(sub.max_deliver, 3);
        assert_eq!(sub.ack_wait, Duration::from_secs(1));
        assert_eq!(sub.batch_size, 4);
        assert_eq!(sub.expires, Duration::from_millis(200));
        assert!(!sub.replay_from_start);
    }

    #[test]
    fn env_overlay_sets_every_key() {
        let lookup = env(&[
            ("NATS_CONSUMER_MAX_DELIVER", "7"),
            ("NATS_CONSUMER_ACK_WAIT", "500ms"),
            ("NATS_CONSUMER_BACKOFF", "1s, 2s,3s"),
            ("NATS_CONSUMER_BATCH_SIZE", "64"),
            ("NATS_CONSUMER_EXPIRES", "2"),
            ("NATS_CONSUMER_CONCURRENCY", "8"),
            ("NATS_CONSUMER_DEAD_LETTER", "off"),
            ("NATS_CONSUMER_DRAIN_TIMEOUT", "1m"),
        ]);
        let s = ConsumerSpec::builder("ORDERS", "mailer")
            .concurrency(2)
            .from_lookup(DEFAULT_ENV_PREFIX, &lookup)
            .finish()
            .unwrap();
        assert_eq!(s.max_deliver, 7);
        assert_eq!(s.ack_wait, Duration::from_millis(500));
        assert_eq!(
            s.backoff.as_slice(),
            &[
                Duration::from_secs(1),
                Duration::from_secs(2),
                Duration::from_secs(3)
            ]
        );
        assert_eq!(s.batch_size, 64);
        assert_eq!(s.expires, Duration::from_secs(2));
        assert_eq!(s.concurrency, 8, "env overrides the builder");
        assert!(!s.dead_letter);
        assert_eq!(s.drain_timeout, Duration::from_secs(60));
    }

    #[test]
    fn env_overlay_keeps_builder_values_when_unset_and_honours_prefix() {
        let lookup = env(&[
            ("MAILER_MAX_DELIVER", "2"),
            ("NATS_CONSUMER_MAX_DELIVER", "9"),
        ]);
        let s = ConsumerSpec::builder("ORDERS", "mailer")
            .ack_wait(Duration::from_secs(3))
            .from_lookup("MAILER", &lookup)
            .finish()
            .unwrap();
        assert_eq!(s.max_deliver, 2);
        assert_eq!(s.ack_wait, Duration::from_secs(3));
    }

    #[test]
    fn env_overlay_errors_name_the_key_and_surface_at_finish() {
        for (key, value, needle) in [
            ("NATS_CONSUMER_MAX_DELIVER", "many", "whole number"),
            ("NATS_CONSUMER_ACK_WAIT", "soon", "duration"),
            ("NATS_CONSUMER_BACKOFF", "1s,soon", "comma list"),
            ("NATS_CONSUMER_DEAD_LETTER", "maybe", "true or false"),
        ] {
            let lookup = env(&[(key, value)]);
            let err = ConsumerSpec::builder("ORDERS", "mailer")
                .from_lookup(DEFAULT_ENV_PREFIX, &lookup)
                .finish()
                .unwrap_err();
            let msg = err.to_string();
            assert!(matches!(err, EventsError::Config(_)), "{msg}");
            assert!(msg.contains(key) && msg.contains(needle), "{msg}");
        }
    }

    #[test]
    fn validation_rejects_zeroes_and_bad_filters() {
        let zero_max = ConsumerSpec::builder("S", "d").max_deliver(0).finish();
        assert!(matches!(zero_max, Err(EventsError::Config(m)) if m.contains("max_deliver")));
        let zero_batch = ConsumerSpec::builder("S", "d").batch_size(0).finish();
        assert!(matches!(zero_batch, Err(EventsError::Config(m)) if m.contains("batch_size")));
        let zero_conc = ConsumerSpec::builder("S", "d").concurrency(0).finish();
        assert!(matches!(zero_conc, Err(EventsError::Config(m)) if m.contains("concurrency")));
        let zero_wait = ConsumerSpec::builder("S", "d")
            .ack_wait(Duration::ZERO)
            .finish();
        assert!(matches!(zero_wait, Err(EventsError::Config(m)) if m.contains("ack_wait")));
        let bad_filter = ConsumerSpec::builder("S", "d").filter("orders..x").finish();
        assert!(matches!(bad_filter, Err(EventsError::Subject(_))));
    }
}
