//! Fixture events. Every subject lives under `tests.`, so one stream (`STREAM`, subjects
//! `tests.>`) covers all suites.

use mbr_events_core::Event;
use serde::{Deserialize, Serialize};

/// Stream the suites publish into; adapters that need streams create it before running a suite.
pub const STREAM: &str = "MBR_TESTS";
/// Subjects `STREAM` must cover.
pub const SUBJECTS: &[&str] = &["tests.>"];

/// The smallest event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ping {
    /// Sequence number chosen by the test.
    pub seq: u64,
}

impl Event for Ping {
    const SUBJECT: &'static str = "tests.ping";
}

/// A realistic payload with a nested value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderPlaced {
    /// Order id.
    pub order_id: String,
    /// Total in cents.
    pub total_cents: u64,
}

impl Event for OrderPlaced {
    const SUBJECT: &'static str = "tests.orders.placed";
}

/// An event whose schema version is not the default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionedV2 {
    /// Free text.
    pub note: String,
}

impl Event for VersionedV2 {
    const SUBJECT: &'static str = "tests.versioned";
    const VERSION: u16 = 2;
}
