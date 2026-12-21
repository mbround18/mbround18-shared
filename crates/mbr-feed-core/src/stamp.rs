//! What the relay needs to know about a row, and one read's worth of rows.

use std::time::SystemTime;

/// A row's position and age.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowStamp {
    /// Assigned in insert order (for example `BIGSERIAL`). Ids may commit out of order.
    pub id: i64,
    /// When the row was inserted, by the same clock as [`Batch::now`]. For Postgres, a column
    /// defaulting to `clock_timestamp()`, not `now()` (see `docs/guides/feed.md`).
    pub at: SystemTime,
}

/// Implemented by the service's row type.
pub trait Stamped {
    /// The row's id and insert time.
    fn stamp(&self) -> RowStamp;
}

/// The rows a source returned for one read, with the source's clock at that read.
#[derive(Debug, Clone)]
pub struct Batch<R> {
    /// Rows with `id > after`, ascending by id, at most the source's batch size.
    pub rows: Vec<R>,
    /// The source's clock when it read the rows (the database's own clock for Postgres), so
    /// the commit grace is measured on one clock.
    pub now: SystemTime,
}
