//! Where rows come from and where they go.

use std::future::Future;

use crate::{Batch, FeedError, Stamped};

/// Reads rows after a cursor.
///
/// Each call runs in its own task under the feed's timeout, so a source that hangs, fails or
/// panics costs one poll, not the feed. A source that must block wraps itself in
/// `tokio::task::spawn_blocking`.
pub trait EventSource: Send + Sync + 'static {
    /// The row type.
    type Row: Stamped + Send + 'static;

    /// Rows with `id > after`, ascending, at most one batch.
    fn poll(&self, after: i64) -> impl Future<Output = Result<Batch<Self::Row>, FeedError>> + Send;

    /// The highest id committed now, or 0 for an empty table. The feed starts after it.
    fn high_water(&self) -> impl Future<Output = Result<i64, FeedError>> + Send;
}

/// Receives each row once.
pub trait EventSink: Send + Sync + 'static {
    /// The row type.
    type Row;

    /// Deliver a row; returns how many receivers it reached. 0 is counted as dropped, not as
    /// an error.
    fn publish(&self, row: Self::Row) -> usize;

    /// Called after every poll, to drop receivers that went away. Returns how many went.
    fn reap(&self) -> usize {
        0
    }
}
