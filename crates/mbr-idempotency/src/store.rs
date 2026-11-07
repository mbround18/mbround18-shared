//! The [`IdempotencyStore`] port.

use std::time::{Duration, SystemTime};

use crate::error::IdempotencyError;
use crate::{Claim, Fingerprint, RecordKey, StoredResponse};

/// Where records live. Each method is one atomic step; implementations must be safe to call
/// from many tasks (and, for shared stores, many processes) at once.
pub trait IdempotencyStore: Send + Sync + 'static {
    /// Claim `key` for the request with `fingerprint` at `now`.
    ///
    /// - absent, expired (`expires_at <= now`) or an in-flight record whose lease ended →
    ///   a new in-flight record (`leased_until = now + lease`, `expires_at = now + ttl`) and
    ///   [`Claim::Fresh`];
    /// - a different fingerprint → [`Claim::Mismatch`];
    /// - in flight under a valid lease → [`Claim::InFlight`];
    /// - done → [`Claim::Replay`].
    ///
    /// # Errors
    /// The store could not be reached; the layer answers 503 and does not run the handler.
    fn claim(
        &self,
        key: &RecordKey,
        fingerprint: Fingerprint,
        now: SystemTime,
        lease: Duration,
        ttl: Duration,
    ) -> impl Future<Output = Result<Claim, IdempotencyError>> + Send;

    /// Store the response for a key this caller claimed; it is replayed until `expires_at`.
    ///
    /// # Errors
    /// The store could not be reached. The record stays in flight until its lease ends.
    fn complete(
        &self,
        key: &RecordKey,
        response: StoredResponse,
        expires_at: SystemTime,
    ) -> impl Future<Output = Result<(), IdempotencyError>> + Send;

    /// Drop an in-flight record so the next request with this key runs the handler again.
    /// A completed record is left alone.
    ///
    /// # Errors
    /// The store could not be reached. The record stays in flight until its lease ends.
    fn release(&self, key: &RecordKey)
    -> impl Future<Output = Result<(), IdempotencyError>> + Send;

    /// Delete every record with `expires_at <= now`; returns how many were deleted.
    ///
    /// # Errors
    /// The store could not be reached.
    fn sweep(&self, now: SystemTime) -> impl Future<Output = Result<u64, IdempotencyError>> + Send;
}

/// `now + d`, saturating at `now` if the addition overflows (it never does for sane TTLs).
pub(crate) fn after(now: SystemTime, d: Duration) -> SystemTime {
    now.checked_add(d).unwrap_or(now)
}
