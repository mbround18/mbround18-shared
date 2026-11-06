//! The [`Clock`] port: every date decision reads "today" from here, never the system directly.

use time::{Date, OffsetDateTime};

/// Source of the current time.
pub trait Clock: Send + Sync {
    /// The current instant.
    fn now(&self) -> OffsetDateTime;

    /// Today's date (UTC).
    fn today(&self) -> Date {
        self.now().date()
    }
}

/// The real clock.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> OffsetDateTime {
        OffsetDateTime::now_utc()
    }
}

/// A clock stopped at one instant (feature `testing`).
#[cfg(any(test, feature = "testing"))]
#[derive(Clone, Copy, Debug)]
pub struct FixedClock(pub OffsetDateTime);

#[cfg(any(test, feature = "testing"))]
impl FixedClock {
    /// Midnight UTC on `date`.
    #[must_use]
    pub const fn on(date: Date) -> Self {
        Self(date.midnight().assume_utc())
    }
}

#[cfg(any(test, feature = "testing"))]
impl Clock for FixedClock {
    fn now(&self) -> OffsetDateTime {
        self.0
    }
}
