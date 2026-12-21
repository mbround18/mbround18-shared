//! [`MemSource`]: a scripted in-memory source (feature `mem`).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use crate::{Batch, EventSource, FeedError, RowStamp, Stamped};

/// A plain row for tests and examples: an id, an insert time and a topic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemRow {
    /// The row id.
    pub id: i64,
    /// Insert time.
    pub at: SystemTime,
    /// What it is about (a world, a room, a user).
    pub topic: u64,
}

impl Stamped for MemRow {
    fn stamp(&self) -> RowStamp {
        RowStamp {
            id: self.id,
            at: self.at,
        }
    }
}

#[derive(Debug)]
enum Scripted {
    Fail(String),
    Hang,
    Panic,
}

#[derive(Debug)]
struct Inner<R> {
    rows: BTreeMap<i64, R>,
    held: BTreeSet<i64>,
    now: SystemTime,
    batch: usize,
    script: VecDeque<Scripted>,
    high_water_failures: u32,
    polls: u64,
}

/// A source over an in-memory table. Clones share the table.
///
/// [`hold`](Self::hold) hides a row as an uncommitted transaction would, so tests can stage
/// out-of-order commits; the `*_next` methods script the next read's failure.
#[derive(Debug)]
pub struct MemSource<R> {
    inner: Arc<Mutex<Inner<R>>>,
}

impl<R> Clone for MemSource<R> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<R: Stamped + Clone> Default for MemSource<R> {
    fn default() -> Self {
        Self::new()
    }
}

impl<R: Stamped + Clone> MemSource<R> {
    /// An empty table, batch size 500, clock at 1,000,000 s after the Unix epoch.
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                rows: BTreeMap::new(),
                held: BTreeSet::new(),
                now: SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000),
                batch: 500,
                script: VecDeque::new(),
                high_water_failures: 0,
                polls: 0,
            })),
        }
    }

    fn with<T>(&self, f: impl FnOnce(&mut Inner<R>) -> T) -> T {
        f(&mut self.inner.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Set the batch size.
    #[must_use]
    pub fn with_batch(self, batch: usize) -> Self {
        self.with(|i| i.batch = batch.max(1));
        self
    }

    /// Insert a committed row.
    pub fn push(&self, row: R) {
        self.with(|i| {
            i.rows.insert(row.stamp().id, row);
        });
    }

    /// Insert a row that stays invisible until [`release`](Self::release).
    pub fn push_held(&self, row: R) {
        let id = row.stamp().id;
        self.with(|i| {
            i.held.insert(id);
            i.rows.insert(id, row);
        });
    }

    /// Hide a row, as an uncommitted transaction.
    pub fn hold(&self, id: i64) {
        self.with(|i| i.held.insert(id));
    }

    /// Commit a held row.
    pub fn release(&self, id: i64) {
        self.with(|i| i.held.remove(&id));
    }

    /// Drop a row, as a rolled-back transaction.
    pub fn roll_back(&self, id: i64) {
        self.with(|i| {
            i.held.remove(&id);
            i.rows.remove(&id);
        });
    }

    /// The source's clock.
    #[must_use]
    pub fn now(&self) -> SystemTime {
        self.with(|i| i.now)
    }

    /// Move the source's clock.
    pub fn advance(&self, d: Duration) {
        self.with(|i| i.now += d);
    }

    /// The next read fails with this message.
    pub fn fail_next(&self, message: impl Into<String>) {
        self.with(|i| i.script.push_back(Scripted::Fail(message.into())));
    }

    /// The next read never finishes.
    pub fn hang_next(&self) {
        self.with(|i| i.script.push_back(Scripted::Hang));
    }

    /// The next read panics.
    pub fn panic_next(&self) {
        self.with(|i| i.script.push_back(Scripted::Panic));
    }

    /// The next `n` calls to `high_water` fail.
    pub fn fail_high_water(&self, n: u32) {
        self.with(|i| i.high_water_failures = n);
    }

    /// Reads started so far.
    #[must_use]
    pub fn polls(&self) -> u64 {
        self.with(|i| i.polls)
    }
}

impl<R: Stamped + Clone + Send + 'static> EventSource for MemSource<R> {
    type Row = R;

    fn poll(&self, after: i64) -> impl Future<Output = Result<Batch<R>, FeedError>> + Send {
        let inner = Arc::clone(&self.inner);
        async move {
            let (scripted, batch) = {
                let mut i = inner.lock().unwrap_or_else(PoisonError::into_inner);
                i.polls += 1;
                let scripted = i.script.pop_front();
                let rows = i
                    .rows
                    .range(after.saturating_add(1)..)
                    .filter(|(id, _)| !i.held.contains(id))
                    .take(i.batch)
                    .map(|(_, r)| r.clone())
                    .collect();
                (scripted, Batch { rows, now: i.now })
            };
            match scripted {
                None => Ok(batch),
                Some(Scripted::Fail(m)) => Err(FeedError::Source(m)),
                Some(Scripted::Hang) => std::future::pending().await,
                Some(Scripted::Panic) => panic!("MemSource: scripted panic"),
            }
        }
    }

    fn high_water(&self) -> impl Future<Output = Result<i64, FeedError>> + Send {
        let result = self.with(|i| {
            if i.high_water_failures > 0 {
                i.high_water_failures -= 1;
                return Err(FeedError::Source("MemSource: scripted failure".to_owned()));
            }
            Ok(i.rows
                .keys()
                .rev()
                .find(|id| !i.held.contains(id))
                .copied()
                .unwrap_or(0))
        });
        std::future::ready(result)
    }
}
