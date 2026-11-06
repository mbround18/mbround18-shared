//! `PgJobQueue`: the [`JobQueue`] port over one Postgres table, claiming with
//! `FOR UPDATE SKIP LOCKED` so concurrent workers never share a job.

use std::fmt;
use std::marker::PhantomData;
use std::time::Duration;

use chrono::{DateTime, Utc};
use mbr_testkit::{Clock, SystemClock};
use serde::Serialize;
use serde::de::DeserializeOwned;
use sqlx::types::Json;
use sqlx::{AssertSqlSafe, PgPool};
use tracing::{Instrument as _, info_span};
use uuid::Uuid;

use crate::{Backoff, Job, JobId, JobQueue, Result, ResultExt as _, StoreError};

/// `migrations/0001_mbr_jobs.sql`: creates the default `mbr_jobs` table and its partial index.
/// Copy it into your own migrations directory (rename the table if you use [`PgJobQueue::with_table`]).
pub const JOBS_MIGRATION: &str = include_str!("../migrations/0001_mbr_jobs.sql");

/// Default table name.
pub const DEFAULT_JOBS_TABLE: &str = "mbr_jobs";

/// Leased job queue over a Postgres table. `P` is the JSON payload; `C` supplies `now()` for
/// `available_at`, leases and backoff (production uses [`SystemClock`], tests a `FakeClock`).
pub struct PgJobQueue<P, C = SystemClock> {
    pool: PgPool,
    table: String,
    clock: C,
    _payload: PhantomData<fn() -> P>,
}

impl<P, C: Clone> Clone for PgJobQueue<P, C> {
    fn clone(&self) -> Self {
        Self {
            pool: self.pool.clone(),
            table: self.table.clone(),
            clock: self.clock.clone(),
            _payload: PhantomData,
        }
    }
}

impl<P, C> fmt::Debug for PgJobQueue<P, C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PgJobQueue")
            .field("table", &self.table)
            .finish_non_exhaustive()
    }
}

/// `^[a-z_][a-z0-9_]*$`: the table name is interpolated as an identifier.
fn valid_table(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c == '_')
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

impl<P> PgJobQueue<P, SystemClock> {
    /// Queue over the default `mbr_jobs` table using the system clock.
    #[must_use]
    pub fn new(pool: PgPool) -> Self {
        Self {
            pool,
            table: DEFAULT_JOBS_TABLE.to_owned(),
            clock: SystemClock,
            _payload: PhantomData,
        }
    }
}

impl<P, C: Clock> PgJobQueue<P, C> {
    /// Queue over the default table with an injected clock.
    #[must_use]
    pub fn with_clock(pool: PgPool, clock: C) -> Self {
        Self {
            pool,
            table: DEFAULT_JOBS_TABLE.to_owned(),
            clock,
            _payload: PhantomData,
        }
    }

    /// Use another table (created from [`JOBS_MIGRATION`] with the name replaced).
    ///
    /// # Errors
    /// `StoreError::Config` unless `table` matches `^[a-z_][a-z0-9_]*$`.
    pub fn with_table(mut self, table: &str) -> Result<Self> {
        if !valid_table(table) {
            return Err(StoreError::Config(format!("invalid jobs table {table:?}")));
        }
        table.clone_into(&mut self.table);
        Ok(self)
    }

    /// Table this queue reads and writes.
    #[must_use]
    pub fn table(&self) -> &str {
        &self.table
    }

    fn now(&self) -> DateTime<Utc> {
        DateTime::<Utc>::from(self.clock.now())
    }

    fn sql(&self, template: &str) -> AssertSqlSafe<String> {
        AssertSqlSafe(template.replace("{t}", &self.table))
    }

    fn span(op: &'static str, table: &str) -> tracing::Span {
        info_span!(
            "db.job",
            db.system = "postgresql",
            db.operation = op,
            db.sql.table = table,
            otel.name = op
        )
    }
}

#[derive(sqlx::FromRow)]
struct Row<P> {
    id: Uuid,
    kind: String,
    payload: Json<P>,
    attempts: i32,
    available_at: DateTime<Utc>,
}

impl<P> Row<P> {
    fn into_job(self) -> Job<P> {
        Job {
            id: JobId(self.id),
            kind: self.kind,
            payload: self.payload.0,
            attempts: u32::try_from(self.attempts).unwrap_or_default(),
            available_at: self.available_at,
        }
    }
}

impl<P, C> JobQueue for PgJobQueue<P, C>
where
    P: Serialize + DeserializeOwned + Send + Sync + Unpin + 'static,
    C: Clock + Send + Sync,
{
    type Payload = P;

    async fn enqueue(
        &self,
        kind: &str,
        payload: P,
        run_at: Option<DateTime<Utc>>,
    ) -> Result<JobId> {
        let id = JobId::new();
        let available_at = run_at.unwrap_or_else(|| self.now());
        async {
            sqlx::query(self.sql(
                "INSERT INTO {t} (id, kind, payload, attempts, available_at) VALUES ($1, $2, $3, 0, $4)",
            ))
            .bind(id.0)
            .bind(kind)
            .bind(Json(payload))
            .bind(available_at)
            .execute(&self.pool)
            .await
            .classify()?;
            Ok(id)
        }
        .instrument(Self::span("db.job_enqueue", &self.table))
        .await
    }

    async fn claim(&self, kinds: &[&str], lease: Duration) -> Result<Option<Job<P>>> {
        let now = self.now();
        let leased_until = now + chrono::Duration::from_std(lease).unwrap_or(chrono::Duration::MAX);
        let kinds: Vec<String> = kinds.iter().map(|k| (*k).to_owned()).collect();
        async {
            let row: Option<Row<P>> = sqlx::query_as(self.sql(
                "UPDATE {t} SET leased_until = $1 \
                 WHERE id = (\
                     SELECT id FROM {t} \
                     WHERE (cardinality($2::text[]) = 0 OR kind = ANY($2)) \
                       AND completed_at IS NULL \
                       AND available_at <= $3 \
                       AND (leased_until IS NULL OR leased_until <= $3) \
                     ORDER BY available_at, id \
                     LIMIT 1 \
                     FOR UPDATE SKIP LOCKED) \
                 RETURNING id, kind, payload, attempts, available_at",
            ))
            .bind(leased_until)
            .bind(&kinds)
            .bind(now)
            .fetch_optional(&self.pool)
            .await
            .classify()?;
            Ok(row.map(Row::into_job))
        }
        .instrument(Self::span("db.job_claim", &self.table))
        .await
    }

    async fn complete(&self, id: JobId) -> Result<()> {
        let now = self.now();
        async {
            let done = sqlx::query(self.sql(
                "UPDATE {t} SET completed_at = $2, leased_until = NULL \
                 WHERE id = $1 AND completed_at IS NULL",
            ))
            .bind(id.0)
            .bind(now)
            .execute(&self.pool)
            .await
            .classify()?;
            if done.rows_affected() == 0 {
                return Err(StoreError::NotFound);
            }
            Ok(())
        }
        .instrument(Self::span("db.job_complete", &self.table))
        .await
    }

    async fn fail(&self, id: JobId, backoff: Backoff, reason: &str) -> Result<()> {
        let now = self.now();
        // `attempts` in the expression is the value before this failure, which is exactly the
        // exponent `Backoff::delay(attempts + 1)` uses; `LEAST` caps it like `delay` does.
        async {
            let done = sqlx::query(self.sql(
                "UPDATE {t} SET attempts = attempts + 1, leased_until = NULL, last_error = $2, \
                     available_at = $3 + make_interval(secs => LEAST($4, $5 * power($6, attempts))) \
                 WHERE id = $1 AND completed_at IS NULL",
            ))
            .bind(id.0)
            .bind(reason)
            .bind(now)
            .bind(backoff.max.as_secs_f64())
            .bind(backoff.base.as_secs_f64())
            .bind(f64::from(backoff.factor))
            .execute(&self.pool)
            .await
            .classify()?;
            if done.rows_affected() == 0 {
                return Err(StoreError::NotFound);
            }
            Ok(())
        }
        .instrument(Self::span("db.job_fail", &self.table))
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::valid_table;

    #[test]
    fn table_validation() {
        assert!(valid_table("mbr_jobs"));
        assert!(valid_table("_j1"));
        for bad in ["", "Jobs", "1j", "a-b", "a;drop", "a.b"] {
            assert!(!valid_table(bad), "{bad}");
        }
    }
}
