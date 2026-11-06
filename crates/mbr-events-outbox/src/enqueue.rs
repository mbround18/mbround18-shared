//! [`Outbox::enqueue`]: write an envelope into `mbr_outbox` on the caller's connection.

use chrono::{DateTime, Utc};
use mbr_events_core::{Envelope, Event, HeaderMap, RawEnvelope};
use mbr_store_core::{Result, StoreError};
use mbr_store_postgres::classify;
use sqlx::PgConnection;
use sqlx::types::Json;
use uuid::Uuid;

/// SQLSTATE `undefined_table`.
const UNDEFINED_TABLE: &str = "42P01";

/// The error text when the table is absent.
pub const MISSING_TABLE: &str = "mbr_outbox missing; apply mbr-events-outbox migration 0001";

/// Enqueue and housekeeping statements. Everything runs on the connection you pass, so an
/// `enqueue` inside a transaction commits or rolls back with the business write.
#[derive(Debug, Clone, Copy)]
pub struct Outbox;

impl Outbox {
    /// Store `env` for the relay. `created_at = next_attempt_at = env.occurred_at`.
    ///
    /// Headers are the envelope's own (`Nats-Msg-Id`, `Content-Type`, `Mbr-Schema-Version`,
    /// `Mbr-Correlation-Id`); add trace context with [`Self::enqueue_raw`].
    ///
    /// # Errors
    /// `Other(MISSING_TABLE)` when the migration was not applied; `Conflict` when the envelope
    /// id was already enqueued; the classified driver error otherwise.
    pub async fn enqueue<T: Event>(conn: &mut PgConnection, env: &Envelope<T>) -> Result<Uuid> {
        let raw = env.to_raw().map_err(|e| StoreError::Other(e.into()))?;
        let headers = raw.headers();
        Self::enqueue_raw(conn, raw, headers, env.occurred_at).await
    }

    /// Store an untyped envelope with explicit headers and enqueue time.
    ///
    /// # Errors
    /// As [`Self::enqueue`].
    pub async fn enqueue_raw(
        conn: &mut PgConnection,
        raw: RawEnvelope,
        headers: HeaderMap,
        created_at: DateTime<Utc>,
    ) -> Result<Uuid> {
        let span = tracing::info_span!(
            "outbox.enqueue",
            db.system = "postgresql",
            db.operation = "INSERT",
            messaging.destination.name = %raw.subject,
            messaging.message.id = %raw.id,
        );
        let _enter = span.enter();
        sqlx::query(
            "INSERT INTO mbr_outbox (id, subject, headers, payload, created_at, next_attempt_at) \
             VALUES ($1, $2, $3, $4, $5, $5)",
        )
        .bind(raw.id)
        .bind(&raw.subject)
        .bind(Json(&headers))
        .bind(raw.body.as_ref())
        .bind(created_at)
        .execute(conn)
        .await
        .map_err(map_sql)?;
        Ok(raw.id)
    }

    /// Delete rows sent before `cutoff`; returns how many went. Retention is the adopter's job.
    ///
    /// # Errors
    /// The classified driver error.
    pub async fn purge_sent_before(conn: &mut PgConnection, cutoff: DateTime<Utc>) -> Result<u64> {
        let done = sqlx::query("DELETE FROM mbr_outbox WHERE sent_at IS NOT NULL AND sent_at < $1")
            .bind(cutoff)
            .execute(conn)
            .await
            .map_err(map_sql)?;
        Ok(done.rows_affected())
    }

    /// Rows still waiting to be published.
    ///
    /// # Errors
    /// As [`Self::purge_sent_before`].
    pub async fn pending_count(conn: &mut PgConnection) -> Result<u64> {
        let n: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM mbr_outbox WHERE sent_at IS NULL AND failed_at IS NULL",
        )
        .fetch_one(conn)
        .await
        .map_err(map_sql)?;
        Ok(u64::try_from(n).unwrap_or_default())
    }

    /// Fetch one row by id (operators, tests).
    ///
    /// # Errors
    /// `NotFound` when the id is unknown.
    pub async fn get(conn: &mut PgConnection, id: Uuid) -> Result<crate::OutboxRow> {
        sqlx::query_as(
            "SELECT id, subject, headers, payload, created_at, next_attempt_at, attempts, \
             sent_at, failed_at, last_error FROM mbr_outbox WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(conn)
        .await
        .map_err(map_sql)?
        .ok_or(StoreError::NotFound)
    }
}

/// `classify`, plus a named error for the one schema mistake every adopter makes once.
pub(crate) fn map_sql(e: sqlx::Error) -> StoreError {
    if let sqlx::Error::Database(db) = &e
        && db.code().as_deref() == Some(UNDEFINED_TABLE)
    {
        return StoreError::Other(MISSING_TABLE.into());
    }
    classify(e)
}
