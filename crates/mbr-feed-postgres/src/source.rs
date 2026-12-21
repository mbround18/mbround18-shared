//! [`PgSource`]: rows after a cursor from a table, with the database's own clock.

use std::future::Future;
use std::marker::PhantomData;
use std::sync::Arc;
use std::time::SystemTime;

use chrono::{DateTime, Utc};
use mbr_feed_core::{Batch, EventSource, FeedError, Stamped};
use sqlx::postgres::PgRow;
use sqlx::{AssertSqlSafe, FromRow, PgPool, Row as _};

use crate::error::{Result, qualified};

/// Reads an append-only table for a feed.
///
/// Each read runs `SELECT t.*, clock_timestamp() … WHERE id > $1 ORDER BY id LIMIT $2`, so the
/// batch's `now` is the database's clock, the same clock that stamped the rows. The row's
/// stamp column must default to `clock_timestamp()`, not `now()`: `now()` is when the
/// transaction started, which can make a late-committing row look settled too early.
pub struct PgSource<T> {
    pool: PgPool,
    poll_sql: Arc<str>,
    high_water_sql: Arc<str>,
    batch: i64,
    _row: PhantomData<fn() -> T>,
}

impl<T> std::fmt::Debug for PgSource<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PgSource")
            .field("batch", &self.batch)
            .finish_non_exhaustive()
    }
}

impl<T> PgSource<T> {
    /// Read `table` (optionally `schema.table`) through `pool`.
    pub fn builder(pool: PgPool, table: impl Into<String>) -> PgSourceBuilder<T> {
        PgSourceBuilder {
            pool,
            table: table.into(),
            id_column: "id".to_owned(),
            batch: 500,
            _row: PhantomData,
        }
    }
}

/// Settings for a [`PgSource`].
#[must_use]
pub struct PgSourceBuilder<T> {
    pool: PgPool,
    table: String,
    id_column: String,
    batch: i64,
    _row: PhantomData<fn() -> T>,
}

impl<T> PgSourceBuilder<T> {
    /// The id column. Default `id`.
    pub fn id_column(mut self, column: impl Into<String>) -> Self {
        self.id_column = column.into();
        self
    }

    /// Rows per read. Default 500.
    pub fn batch(mut self, rows: u32) -> Self {
        self.batch = i64::from(rows.max(1));
        self
    }

    /// Validate the names and build the source.
    ///
    /// # Errors
    /// [`Error::Identifier`](crate::Error::Identifier) for a table or column that is not a
    /// plain identifier.
    pub fn build(self) -> Result<PgSource<T>> {
        let table = qualified(&self.table)?;
        let id = qualified(&self.id_column)?;
        Ok(PgSource {
            pool: self.pool,
            poll_sql: format!(
                "SELECT t.*, clock_timestamp() AS mbr_feed_now FROM {table} t \
                 WHERE t.{id} > $1 ORDER BY t.{id} LIMIT $2"
            )
            .into(),
            high_water_sql: format!("SELECT coalesce(max({id}), 0)::bigint FROM {table}").into(),
            batch: self.batch,
            _row: PhantomData,
        })
    }
}

fn source_error(e: &sqlx::Error) -> FeedError {
    FeedError::Source(e.to_string())
}

impl<T> EventSource for PgSource<T>
where
    T: for<'r> FromRow<'r, PgRow> + Stamped + Send + Unpin + 'static,
{
    type Row = T;

    fn poll(
        &self,
        after: i64,
    ) -> impl Future<Output = std::result::Result<Batch<T>, FeedError>> + Send {
        let pool = self.pool.clone();
        let sql = Arc::clone(&self.poll_sql);
        let batch = self.batch;
        async move {
            let rows = sqlx::query(AssertSqlSafe(sql.to_string()))
                .bind(after)
                .bind(batch)
                .fetch_all(&pool)
                .await
                .map_err(|e| source_error(&e))?;
            let now = match rows.first() {
                Some(row) => row
                    .try_get::<DateTime<Utc>, _>("mbr_feed_now")
                    .map_err(|e| source_error(&e))?
                    .into(),
                None => SystemTime::now(),
            };
            let rows = rows
                .iter()
                .map(T::from_row)
                .collect::<std::result::Result<Vec<T>, _>>()
                .map_err(|e| source_error(&e))?;
            Ok(Batch { rows, now })
        }
    }

    fn high_water(&self) -> impl Future<Output = std::result::Result<i64, FeedError>> + Send {
        let pool = self.pool.clone();
        let sql = Arc::clone(&self.high_water_sql);
        async move {
            sqlx::query_scalar::<_, i64>(AssertSqlSafe(sql.to_string()))
                .fetch_one(&pool)
                .await
                .map_err(|e| source_error(&e))
        }
    }
}
