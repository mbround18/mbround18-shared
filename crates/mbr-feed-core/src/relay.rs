//! What has been sent, and how far the cursor may safely move.
//!
//! Rows are delivered as soon as they are seen. The cursor advances, in id order, through rows
//! older than `now - grace`, and stops at the first younger one: a younger row means a lower id
//! might still be in flight. Ids above the cursor that were already sent are remembered so a
//! re-read doesn't send them twice; ids at or below the cursor are forgotten.

use std::collections::BTreeSet;
use std::time::Duration;

use crate::{Batch, Stamped};

/// The cursor and the ids already delivered above it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relay {
    cursor: i64,
    sent: BTreeSet<i64>,
}

impl Relay {
    /// A relay that has settled everything up to and including `after`.
    #[must_use]
    pub const fn new(after: i64) -> Self {
        Self {
            cursor: after,
            sent: BTreeSet::new(),
        }
    }

    /// Every id at or below this is settled: delivered, or never coming. Poll after it.
    #[must_use]
    pub const fn cursor(&self) -> i64 {
        self.cursor
    }

    /// How many ids above the cursor have been delivered.
    #[must_use]
    pub fn tracked(&self) -> usize {
        self.sent.len()
    }

    /// Take one read: returns the rows not delivered before, in id order, and moves the
    /// cursor through rows older than `batch.now - grace`.
    pub fn absorb<R: Stamped>(&mut self, batch: Batch<R>, grace: Duration) -> Vec<R> {
        let horizon = batch.now.checked_sub(grace);
        let mut rows = batch.rows;
        rows.sort_by_key(|r| r.stamp().id);

        let mut settling = true;
        let mut cursor = self.cursor;
        let mut fresh = Vec::new();
        for row in rows {
            let stamp = row.stamp();
            if stamp.id <= self.cursor {
                continue;
            }
            if settling {
                if horizon.is_some_and(|h| stamp.at <= h) {
                    cursor = stamp.id;
                } else {
                    settling = false;
                }
            }
            if self.sent.insert(stamp.id) {
                fresh.push(row);
            }
        }
        self.cursor = cursor;
        self.sent = self.sent.split_off(&cursor.saturating_add(1));
        fresh
    }

    /// Take a read of rows beyond those already delivered (a later page of the same poll):
    /// returns the rows not delivered before, and never moves the cursor, since rows between
    /// the cursor and this page may still be unsettled.
    pub fn absorb_beyond<R: Stamped>(&mut self, batch: Batch<R>) -> Vec<R> {
        let mut rows = batch.rows;
        rows.sort_by_key(|r| r.stamp().id);
        rows.into_iter()
            .filter(|r| {
                let id = r.stamp().id;
                id > self.cursor && self.sent.insert(id)
            })
            .collect()
    }
}
