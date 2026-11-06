//! `JobQueue` port: leased, at-least-once background jobs with exponential backoff.

use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::Result;

/// Identifier of a queued job.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct JobId(pub Uuid);

impl JobId {
    /// A fresh random id.
    #[must_use]
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

impl Default for JobId {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Display for JobId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// A claimed job.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job<P> {
    /// Identifier to pass to `complete` / `fail`.
    pub id: JobId,
    /// Routing key chosen at `enqueue`.
    pub kind: String,
    /// Caller-defined payload.
    pub payload: P,
    /// Number of times the job has been failed so far.
    pub attempts: u32,
    /// Earliest time the job became claimable.
    pub available_at: DateTime<Utc>,
}

/// Exponential backoff applied by `fail`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Backoff {
    /// Delay after the first failure.
    pub base: Duration,
    /// Upper bound for the delay.
    pub max: Duration,
    /// Multiplier per additional failure.
    pub factor: f32,
}

impl Default for Backoff {
    /// 1 s, capped at 10 min, doubling.
    fn default() -> Self {
        Self {
            base: Duration::from_secs(1),
            max: Duration::from_secs(600),
            factor: 2.0,
        }
    }
}

impl Backoff {
    /// Delay before a job that has now failed `attempts` times becomes claimable again:
    /// `min(max, base * factor^(attempts - 1))`; `attempts == 0` is treated as 1.
    #[must_use]
    pub fn delay(&self, attempts: u32) -> Duration {
        let exponent = i32::try_from(attempts.saturating_sub(1)).unwrap_or(i32::MAX);
        let secs = self.base.as_secs_f64() * f64::from(self.factor).powi(exponent);
        if !secs.is_finite() || secs >= self.max.as_secs_f64() {
            self.max
        } else {
            Duration::from_secs_f64(secs)
        }
    }
}

/// Leased job queue. A claimed job is invisible until `lease` elapses or `complete` / `fail` is
/// called; `fail` increments `attempts` and sets `available_at = now + backoff.delay(attempts)`.
pub trait JobQueue: Send + Sync {
    /// Payload type stored with each job.
    type Payload: Serialize + DeserializeOwned + Send;

    /// Add a job, claimable from `run_at` (default: now).
    fn enqueue(
        &self,
        kind: &str,
        payload: Self::Payload,
        run_at: Option<DateTime<Utc>>,
    ) -> impl Future<Output = Result<JobId>> + Send;

    /// Claim the oldest claimable job of one of `kinds` (any kind when empty) for `lease`.
    fn claim(
        &self,
        kinds: &[&str],
        lease: Duration,
    ) -> impl Future<Output = Result<Option<Job<Self::Payload>>>> + Send;

    /// Mark a claimed job done. `NotFound` if it does not exist or was already completed.
    fn complete(&self, id: JobId) -> impl Future<Output = Result<()>> + Send;

    /// Release a claimed job for retry after `backoff`. `NotFound` if unknown or completed.
    fn fail(
        &self,
        id: JobId,
        backoff: Backoff,
        reason: &str,
    ) -> impl Future<Output = Result<()>> + Send;
}

#[cfg(feature = "mem")]
pub use mem::MemoryJobQueue;

#[cfg(feature = "mem")]
mod mem {
    #![allow(
        clippy::unused_async_trait_impl,
        clippy::significant_drop_tightening,
        reason = "the memory adapter answers synchronously under one lock"
    )]

    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
    use std::time::{Duration, SystemTime};

    use chrono::{DateTime, Utc};
    use mbr_testkit::Clock;
    use serde::Serialize;
    use serde::de::DeserializeOwned;

    use super::{Backoff, Job, JobId, JobQueue};
    use crate::{Result, StoreError};

    struct Entry<P> {
        job: Job<P>,
        leased_until: Option<SystemTime>,
        completed: bool,
        last_error: Option<String>,
    }

    /// In-memory [`JobQueue`] whose leases expire against an injected [`Clock`].
    pub struct MemoryJobQueue<P, C: Clock> {
        entries: Arc<Mutex<Vec<Entry<P>>>>,
        clock: C,
    }

    impl<P, C: Clock + Clone> Clone for MemoryJobQueue<P, C> {
        fn clone(&self) -> Self {
            Self {
                entries: Arc::clone(&self.entries),
                clock: self.clock.clone(),
            }
        }
    }

    impl<P, C: Clock> std::fmt::Debug for MemoryJobQueue<P, C> {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            let n = self.entries.lock().map_or(0, |e| e.len());
            f.debug_struct("MemoryJobQueue")
                .field("jobs", &n)
                .finish_non_exhaustive()
        }
    }

    impl<P, C: Clock> MemoryJobQueue<P, C> {
        /// Empty queue.
        pub fn new(clock: C) -> Self {
            Self {
                entries: Arc::new(Mutex::new(Vec::new())),
                clock,
            }
        }

        fn now(&self) -> SystemTime {
            self.clock.now()
        }

        fn lock(&self) -> MutexGuard<'_, Vec<Entry<P>>> {
            self.entries.lock().unwrap_or_else(PoisonError::into_inner)
        }

        /// Last `reason` passed to `fail` for a job (tests).
        pub fn last_error(&self, id: JobId) -> Option<String> {
            let entries = self.lock();
            entries
                .iter()
                .find(|e| e.job.id == id)
                .and_then(|e| e.last_error.clone())
        }
    }

    fn to_system(t: DateTime<Utc>) -> SystemTime {
        SystemTime::from(t)
    }

    impl<P, C> JobQueue for MemoryJobQueue<P, C>
    where
        P: Serialize + DeserializeOwned + Clone + Send + Sync + 'static,
        C: Clock,
    {
        type Payload = P;

        async fn enqueue(
            &self,
            kind: &str,
            payload: P,
            run_at: Option<DateTime<Utc>>,
        ) -> Result<JobId> {
            let id = JobId::new();
            let available_at = run_at.unwrap_or_else(|| DateTime::<Utc>::from(self.now()));
            let mut entries = self.lock();
            entries.push(Entry {
                job: Job {
                    id,
                    kind: kind.to_owned(),
                    payload,
                    attempts: 0,
                    available_at,
                },
                leased_until: None,
                completed: false,
                last_error: None,
            });
            Ok(id)
        }

        async fn claim(&self, kinds: &[&str], lease: Duration) -> Result<Option<Job<P>>> {
            let now = self.now();
            let mut entries = self.lock();
            let candidate = entries
                .iter_mut()
                .filter(|e| !e.completed)
                .filter(|e| kinds.is_empty() || kinds.contains(&e.job.kind.as_str()))
                .filter(|e| to_system(e.job.available_at) <= now)
                .filter(|e| e.leased_until.is_none_or(|until| until <= now))
                .min_by_key(|e| e.job.available_at);
            Ok(candidate.map(|e| {
                e.leased_until = Some(now + lease);
                e.job.clone()
            }))
        }

        async fn complete(&self, id: JobId) -> Result<()> {
            let mut entries = self.lock();
            let entry = entries
                .iter_mut()
                .find(|e| e.job.id == id && !e.completed)
                .ok_or(StoreError::NotFound)?;
            entry.completed = true;
            entry.leased_until = None;
            Ok(())
        }

        async fn fail(&self, id: JobId, backoff: Backoff, reason: &str) -> Result<()> {
            let now = self.now();
            let mut entries = self.lock();
            let entry = entries
                .iter_mut()
                .find(|e| e.job.id == id && !e.completed)
                .ok_or(StoreError::NotFound)?;
            entry.job.attempts = entry.job.attempts.saturating_add(1);
            entry.job.available_at = DateTime::<Utc>::from(now + backoff.delay(entry.job.attempts));
            entry.leased_until = None;
            entry.last_error = Some(reason.to_owned());
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_doubles_from_base_and_caps_at_max() {
        let b = Backoff::default();
        assert_eq!(b.delay(0), Duration::from_secs(1));
        assert_eq!(b.delay(1), Duration::from_secs(1));
        assert_eq!(b.delay(2), Duration::from_secs(2));
        assert_eq!(b.delay(3), Duration::from_secs(4));
        assert_eq!(b.delay(10), Duration::from_secs(512));
        assert_eq!(b.delay(11), Duration::from_secs(600));
        assert_eq!(b.delay(u32::MAX), Duration::from_secs(600));
    }

    #[test]
    fn backoff_with_custom_factor() {
        let b = Backoff {
            base: Duration::from_millis(100),
            max: Duration::from_secs(5),
            factor: 1.5,
        };
        assert_eq!(b.delay(1), Duration::from_millis(100));
        assert_eq!(b.delay(2), Duration::from_millis(150));
        assert_eq!(b.delay(100), Duration::from_secs(5));
    }
}
