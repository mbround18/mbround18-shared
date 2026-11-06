//! Wall-clock and monotonic time behind a trait, with a shareable fake.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// A source of wall-clock ([`SystemTime`]) and monotonic ([`Instant`]) time.
///
/// Production code takes `impl Clock` or `Arc<dyn Clock>` and never calls
/// `SystemTime::now()` / `Instant::now()` directly, so tests can drive time with [`FakeClock`].
pub trait Clock: Send + Sync {
    /// Current wall-clock time.
    fn now(&self) -> SystemTime;
    /// Current monotonic instant. Never moves backwards.
    fn instant(&self) -> Instant;
}

/// The real clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> SystemTime {
        SystemTime::now()
    }
    fn instant(&self) -> Instant {
        Instant::now()
    }
}

#[derive(Debug)]
struct State {
    now: SystemTime,
    instant_base: Instant,
    offset: Duration,
}

/// A clock that only moves when told to. `Clone` shares the underlying state, so a clone handed
/// to the code under test observes every `advance`/`set` made in the test body.
#[derive(Debug, Clone)]
pub struct FakeClock(Arc<Mutex<State>>);

impl FakeClock {
    /// A fake clock reading `now`.
    #[must_use]
    pub fn new(now: SystemTime) -> Self {
        Self(Arc::new(Mutex::new(State {
            now,
            instant_base: Instant::now(),
            offset: Duration::ZERO,
        })))
    }

    /// A fake clock reading `UNIX_EPOCH`.
    #[must_use]
    pub fn epoch() -> Self {
        Self::new(UNIX_EPOCH)
    }

    /// Move both `now()` and `instant()` forward by `d`. Never sleeps.
    pub fn advance(&self, d: Duration) {
        let mut state = self.lock();
        state.now += d;
        state.offset += d;
    }

    /// Set the wall-clock reading. `instant()` is unaffected: monotonic time cannot jump.
    pub fn set(&self, now: SystemTime) {
        self.lock().now = now;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Clock for FakeClock {
    fn now(&self) -> SystemTime {
        self.lock().now
    }
    fn instant(&self) -> Instant {
        let state = self.lock();
        state.instant_base + state.offset
    }
}

impl<C: Clock + ?Sized> Clock for &C {
    fn now(&self) -> SystemTime {
        (**self).now()
    }
    fn instant(&self) -> Instant {
        (**self).instant()
    }
}

impl<C: Clock + ?Sized> Clock for Arc<C> {
    fn now(&self) -> SystemTime {
        (**self).now()
    }
    fn instant(&self) -> Instant {
        (**self).instant()
    }
}

impl<C: Clock + ?Sized> Clock for Box<C> {
    fn now(&self) -> SystemTime {
        (**self).now()
    }
    fn instant(&self) -> Instant {
        (**self).instant()
    }
}
