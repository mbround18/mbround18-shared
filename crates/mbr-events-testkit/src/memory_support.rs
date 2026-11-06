//! `PublishedInspector` and `Redeliver` for the in-memory bus.

use std::time::Duration;

use mbr_events_core::{Memory, Published};

use crate::publisher_suite::PublishedInspector;
use crate::subscriber_suite::Redeliver;

impl PublishedInspector for Memory {
    fn published(&self) -> impl Future<Output = Vec<Published>> + Send {
        std::future::ready(Self::published(self))
    }

    fn set_failing(&self, failing: bool) -> bool {
        Self::set_failing(self, failing);
        true
    }
}

impl Redeliver for Memory {
    fn redeliver(&self) -> impl Future<Output = ()> + Send {
        self.redeliver_all();
        std::future::ready(())
    }

    fn quiet(&self) -> Duration {
        Duration::ZERO
    }
}
