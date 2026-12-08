//! Server-side storage of issued challenges: single use, expiry, a cap.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::str::FromStr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use mbr_testkit::{Clock, SystemClock};

use crate::{BotCheck, Challenge, Verdict};

/// How long an issued challenge stays live: five minutes.
pub const DEFAULT_TTL: Duration = Duration::from_mins(5);
/// How many live challenges a ledger holds before evicting the oldest.
pub const DEFAULT_CAPACITY: usize = 10_000;

/// `N` bytes from the OS random source.
///
/// # Panics
///
/// When the OS random source is unavailable. Nothing useful can be issued
/// without it, and failing open would be worse.
#[allow(
    clippy::expect_used,
    reason = "no randomness means no safe challenge; failing open is worse"
)]
pub(crate) fn random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).expect("the OS random source is available");
    bytes
}

/// The handle for an issued challenge: 128 random bits, 32 lowercase hex
/// characters on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChallengeId([u8; 16]);

impl ChallengeId {
    /// The raw bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

impl fmt::Display for ChallengeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&hex::encode(self.0))
    }
}

/// A string that is not 32 hex characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a challenge id is 32 hex characters")]
pub struct ChallengeIdError;

impl FromStr for ChallengeId {
    type Err = ChallengeIdError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut bytes = [0u8; 16];
        hex::decode_to_slice(s, &mut bytes).map_err(|_| ChallengeIdError)?;
        Ok(Self(bytes))
    }
}

#[derive(Debug, Default)]
struct Entries {
    /// id → (challenge, issued at, issue sequence number).
    live: HashMap<ChallengeId, (Challenge, Instant, u64)>,
    /// Issue sequence number → id, oldest first, for eviction.
    order: BTreeMap<u64, ChallengeId>,
    next: u64,
}

/// Issued challenges, held in memory until verified, expired or evicted.
///
/// `issue` stores a challenge under a fresh [`ChallengeId`]. `verify` takes
/// the entry out under a lock, so a challenge is judged at most once however
/// many requests race for it, then checks its age against the TTL, then asks
/// the driver. A second `verify` of the same id gets [`Verdict::Failed`].
///
/// The ledger is per process. Behind a load balancer, pin the sign-up flow
/// to one replica or keep challenges in a shared store instead.
pub struct ChallengeLedger<C: Clock = SystemClock> {
    check: Arc<dyn BotCheck>,
    clock: C,
    ttl: Duration,
    capacity: usize,
    entries: Mutex<Entries>,
}

impl<C: Clock> fmt::Debug for ChallengeLedger<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChallengeLedger")
            .field("provider", &self.check.name())
            .field("ttl", &self.ttl)
            .field("capacity", &self.capacity)
            .field("len", &self.len())
            .finish_non_exhaustive()
    }
}

impl ChallengeLedger<SystemClock> {
    /// A ledger for `check` on the system clock, with [`DEFAULT_TTL`] and
    /// [`DEFAULT_CAPACITY`].
    #[must_use]
    pub fn new(check: Arc<dyn BotCheck>) -> Self {
        Self::with_clock(check, SystemClock)
    }
}

impl<C: Clock> ChallengeLedger<C> {
    /// A ledger for `check` that reads time from `clock`.
    #[must_use]
    pub fn with_clock(check: Arc<dyn BotCheck>, clock: C) -> Self {
        Self {
            check,
            clock,
            ttl: DEFAULT_TTL,
            capacity: DEFAULT_CAPACITY,
            entries: Mutex::new(Entries::default()),
        }
    }

    /// How long an issued challenge stays live.
    #[must_use]
    pub const fn with_ttl(mut self, ttl: Duration) -> Self {
        self.ttl = ttl;
        self
    }

    /// How many live challenges to hold; the oldest is evicted beyond this.
    /// Zero is raised to one.
    #[must_use]
    pub fn with_capacity(mut self, capacity: usize) -> Self {
        self.capacity = capacity.max(1);
        self
    }

    /// The configured TTL.
    #[must_use]
    pub const fn ttl(&self) -> Duration {
        self.ttl
    }

    /// The configured cap.
    #[must_use]
    pub const fn capacity(&self) -> usize {
        self.capacity
    }

    /// The driver's name.
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.check.name()
    }

    /// How many challenges are held, expired ones included until they are
    /// verified or evicted.
    #[must_use]
    pub fn len(&self) -> usize {
        self.lock().live.len()
    }

    /// Whether no challenges are held.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Issue and store a challenge. `None` when the driver needs none
    /// ([`crate::Off`]); the caller then verifies with no id.
    ///
    /// # Panics
    ///
    /// When the OS random source is unavailable.
    pub fn issue(&self) -> Option<(ChallengeId, Challenge)> {
        let challenge = self.check.challenge()?;
        let id = ChallengeId(random_bytes());
        let now = self.clock.instant();
        let mut entries = self.lock();
        while entries.live.len() >= self.capacity {
            let Some((_, oldest)) = entries.order.pop_first() else {
                break;
            };
            entries.live.remove(&oldest);
        }
        let seq = entries.next;
        entries.next += 1;
        entries.order.insert(seq, id);
        entries.live.insert(id, (challenge.clone(), now, seq));
        drop(entries);
        Some((id, challenge))
    }

    /// Judge `answer` for the challenge issued as `id`, and spend it.
    ///
    /// - A live id: [`Verdict::Expired`] when older than the TTL, otherwise
    ///   the driver's verdict.
    /// - No id, or one not held (never issued, already verified, evicted):
    ///   the driver's verdict with no challenge, which for [`crate::Pow`] is
    ///   [`Verdict::Missing`] without an answer and [`Verdict::Failed`] with
    ///   one.
    ///
    /// Runs in a `botcheck.verify` span recording `provider` and `verdict`.
    /// The answer and the id are never recorded.
    pub fn verify(&self, id: Option<&ChallengeId>, answer: Option<&str>) -> Verdict {
        let span = tracing::info_span!(
            "botcheck.verify",
            provider = self.check.name(),
            verdict = tracing::field::Empty,
        );
        let _entered = span.enter();
        let taken = id.and_then(|id| self.take(id));
        let verdict = match taken {
            Some((_, issued_at)) if self.clock.instant().duration_since(issued_at) > self.ttl => {
                Verdict::Expired
            }
            Some((challenge, _)) => self.check.check(Some(&challenge), answer),
            None => self.check.check(None, answer),
        };
        span.record("verdict", verdict.as_str());
        verdict
    }

    fn take(&self, id: &ChallengeId) -> Option<(Challenge, Instant)> {
        let mut entries = self.lock();
        let (challenge, issued_at, seq) = entries.live.remove(id)?;
        entries.order.remove(&seq);
        drop(entries);
        Some((challenge, issued_at))
    }

    fn lock(&self) -> MutexGuard<'_, Entries> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
