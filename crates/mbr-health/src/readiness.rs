//! Startup/sync gating: a set of named boolean flags plus an optional "last cycle" freshness
//! window, usable as a [`HealthCheck`].

use std::borrow::Cow;
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::check::{HealthCheck, Status};

#[derive(Debug)]
struct ReadinessInner {
    flags: Vec<(&'static str, AtomicBool)>,
    last_cycle: Mutex<Option<Instant>>,
    max_cycle_age: Mutex<Option<Duration>>,
}

/// Named readiness flags shared between a background task and the health endpoint.
///
/// Clones share state. Every flag starts `false`.
#[derive(Clone, Debug)]
pub struct Readiness(Arc<ReadinessInner>);

impl Readiness {
    /// Declare the flags, all `false`. Order is the order `unmet()` reports them in.
    #[must_use]
    pub fn flags(names: &[&'static str]) -> Self {
        Self(Arc::new(ReadinessInner {
            flags: names.iter().map(|n| (*n, AtomicBool::new(false))).collect(),
            last_cycle: Mutex::new(None),
            max_cycle_age: Mutex::new(None),
        }))
    }

    /// Also require [`Readiness::last_cycle`] to have been recorded within `d`.
    #[must_use]
    pub fn max_cycle_age(self, d: Duration) -> Self {
        *self
            .0
            .max_cycle_age
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(d);
        self
    }

    /// Set a flag.
    ///
    /// # Panics
    /// If `name` was not declared in [`Readiness::flags`] (a programming error).
    pub fn set(&self, name: &str, value: bool) {
        let (_, flag) = self
            .0
            .flags
            .iter()
            .find(|(n, _)| *n == name)
            .unwrap_or_else(|| panic!("unknown readiness flag {name:?}"));
        flag.store(value, Ordering::SeqCst);
    }

    /// Read a flag; unknown names read as `false`.
    #[must_use]
    pub fn get(&self, name: &str) -> bool {
        self.0
            .flags
            .iter()
            .find(|(n, _)| *n == name)
            .is_some_and(|(_, f)| f.load(Ordering::SeqCst))
    }

    /// `true` when `name` was declared in [`Readiness::flags`].
    #[must_use]
    pub fn declared(&self, name: &str) -> bool {
        self.0.flags.iter().any(|(n, _)| *n == name)
    }

    /// Record that a work cycle completed at `at`.
    pub fn last_cycle(&self, at: Instant) {
        *self
            .0
            .last_cycle
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(at);
    }

    /// `true` when every flag is set and the last cycle (if required) is fresh.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.unmet().is_none()
    }

    /// The first unmet condition as a user-safe reason, or `None` when ready.
    #[must_use]
    pub fn unmet(&self) -> Option<Cow<'static, str>> {
        if let Some((name, _)) = self.0.flags.iter().find(|(_, f)| !f.load(Ordering::SeqCst)) {
            return Some(format!("not {name}").into());
        }
        let max = (*self
            .0
            .max_cycle_age
            .lock()
            .unwrap_or_else(PoisonError::into_inner))?;
        let last = *self
            .0
            .last_cycle
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match last {
            Some(at) if at.elapsed() <= max => None,
            Some(_) => {
                Some(format!("last cycle older than {}", humantime::format_duration(max)).into())
            }
            None => Some("no cycle completed yet".into()),
        }
    }

    fn status(&self) -> Status {
        self.unmet().map_or(Status::Up, Status::Down)
    }
}

impl HealthCheck for Readiness {
    fn name(&self) -> &'static str {
        "readiness"
    }

    fn check(&self) -> impl Future<Output = Status> + Send {
        std::future::ready(self.status())
    }
}

/// A [`Readiness`] exposed under a custom check name.
#[derive(Clone, Debug)]
pub struct ReadinessCheck {
    name: Cow<'static, str>,
    inner: Readiness,
}

impl ReadinessCheck {
    /// Wrap `readiness` so it reports as `name`.
    pub fn new(name: impl Into<Cow<'static, str>>, readiness: Readiness) -> Self {
        Self {
            name: name.into(),
            inner: readiness,
        }
    }
}

impl HealthCheck for ReadinessCheck {
    fn name(&self) -> &str {
        &self.name
    }

    fn check(&self) -> impl Future<Output = Status> + Send {
        std::future::ready(self.inner.status())
    }
}
