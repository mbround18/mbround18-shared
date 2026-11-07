//! [`PgIdempotencyStore`] and [`MIGRATOR`] (feature `postgres`).

use std::time::{Duration, SystemTime};

use bytes::Bytes;
use chrono::{DateTime, Utc};
use http::{HeaderName, HeaderValue};
use mbr_store_postgres::Migrator;
use serde_json::Value;
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row as _};

use crate::error::IdempotencyError;
use crate::store::after;
use crate::{Claim, Fingerprint, IdempotencyStore, RecordKey, StoredResponse};

/// The crate's migrations (`0001_mbr_idempotency.sql`).
///
/// Run with `PgStore::migrate_with(&MIGRATOR)` on a database that has no other `sqlx`
/// migrator, or copy the file into your own `migrations/` chain: every migrator shares
/// `_sqlx_migrations`, so two chains that both start at version 1 report drift. The SQL is
/// idempotent.
pub static MIGRATOR: Migrator = mbr_store_postgres::migrate!();

/// The records table name.
pub const TABLE: &str = "mbr_idempotency";

const STATE_IN_FLIGHT: i16 = 0;
const STATE_DONE: i16 = 1;

const CLAIM: &str = "INSERT INTO mbr_idempotency AS r \
        (principal, key, fingerprint, state, leased_until, expires_at) \
     VALUES ($1, $2, $3, 0, $4, $5) \
     ON CONFLICT (principal, key) DO UPDATE SET \
        fingerprint = EXCLUDED.fingerprint, state = 0, status = NULL, headers = NULL, \
        body = NULL, leased_until = EXCLUDED.leased_until, expires_at = EXCLUDED.expires_at \
     WHERE r.expires_at <= $6 OR (r.state = 0 AND r.leased_until <= $6) \
     RETURNING 1 AS claimed";

const READ: &str = "SELECT fingerprint, state, status, headers, body FROM mbr_idempotency \
     WHERE principal = $1 AND key = $2";

/// [`IdempotencyStore`] on the `mbr_idempotency` table. Cheap to clone (it is a pool).
///
/// A claim is one transaction: an `INSERT … ON CONFLICT … DO UPDATE … WHERE <expired or lease
/// over> RETURNING`, then a `SELECT` of the current record when nothing was claimed. Concurrent
/// claims on one key serialise on the primary key, so exactly one is `Fresh`.
#[derive(Clone, Debug)]
pub struct PgIdempotencyStore {
    pool: PgPool,
}

impl PgIdempotencyStore {
    /// A store over `pool`. The table must exist (see [`MIGRATOR`]).
    #[must_use]
    pub const fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// The pool.
    #[must_use]
    pub const fn pool(&self) -> &PgPool {
        &self.pool
    }
}

fn ts(t: SystemTime) -> DateTime<Utc> {
    t.into()
}

fn encode_headers(headers: &[(HeaderName, HeaderValue)]) -> Value {
    Value::Array(
        headers
            .iter()
            .filter_map(|(n, v)| {
                let v = v.to_str().ok()?;
                Some(Value::Array(vec![
                    Value::String(n.as_str().to_owned()),
                    Value::String(v.to_owned()),
                ]))
            })
            .collect(),
    )
}

fn decode_headers(value: Option<Value>) -> Vec<(HeaderName, HeaderValue)> {
    let Some(Value::Array(items)) = value else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|pair| {
            let name = HeaderName::from_bytes(pair.get(0)?.as_str()?.as_bytes()).ok()?;
            let value = HeaderValue::from_str(pair.get(1)?.as_str()?).ok()?;
            Some((name, value))
        })
        .collect()
}

fn decode(row: &PgRow, fingerprint: Fingerprint) -> Result<Claim, IdempotencyError> {
    let stored: Vec<u8> = row.try_get("fingerprint")?;
    if stored.as_slice() != fingerprint.as_bytes() {
        return Ok(Claim::Mismatch);
    }
    let state: i16 = row.try_get("state")?;
    if state != STATE_DONE {
        return Ok(Claim::InFlight);
    }
    let status: Option<i16> = row.try_get("status")?;
    let status = status
        .and_then(|s| u16::try_from(s).ok())
        .ok_or_else(|| IdempotencyError::Store("done record without a status".into()))?;
    let headers: Option<Value> = row.try_get("headers")?;
    let body: Option<Vec<u8>> = row.try_get("body")?;
    Ok(Claim::Replay(StoredResponse {
        status,
        headers: decode_headers(headers),
        body: Bytes::from(body.unwrap_or_default()),
    }))
}

impl IdempotencyStore for PgIdempotencyStore {
    async fn claim(
        &self,
        key: &RecordKey,
        fingerprint: Fingerprint,
        now: SystemTime,
        lease: Duration,
        ttl: Duration,
    ) -> Result<Claim, IdempotencyError> {
        let mut tx = self.pool.begin().await?;
        let claimed = sqlx::query(CLAIM)
            .bind(&key.principal)
            .bind(key.key.as_str())
            .bind(&fingerprint.as_bytes()[..])
            .bind(ts(after(now, lease)))
            .bind(ts(after(now, ttl.max(lease))))
            .bind(ts(now))
            .fetch_optional(&mut *tx)
            .await?;
        let claim = if claimed.is_some() {
            Claim::Fresh
        } else {
            let row = sqlx::query(READ)
                .bind(&key.principal)
                .bind(key.key.as_str())
                .fetch_optional(&mut *tx)
                .await?;
            // Swept between the two statements: tell the client to retry.
            row.map_or(Ok(Claim::InFlight), |row| decode(&row, fingerprint))?
        };
        tx.commit().await?;
        Ok(claim)
    }

    async fn complete(
        &self,
        key: &RecordKey,
        response: StoredResponse,
        expires_at: SystemTime,
    ) -> Result<(), IdempotencyError> {
        let status = i16::try_from(response.status)
            .map_err(|_| IdempotencyError::Store("status out of range".into()))?;
        sqlx::query(
            "UPDATE mbr_idempotency SET state = $3, status = $4, headers = $5, body = $6, \
             leased_until = NULL, expires_at = $7 WHERE principal = $1 AND key = $2",
        )
        .bind(&key.principal)
        .bind(key.key.as_str())
        .bind(STATE_DONE)
        .bind(status)
        .bind(encode_headers(&response.headers))
        .bind(response.body.as_ref())
        .bind(ts(expires_at))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn release(&self, key: &RecordKey) -> Result<(), IdempotencyError> {
        sqlx::query("DELETE FROM mbr_idempotency WHERE principal = $1 AND key = $2 AND state = $3")
            .bind(&key.principal)
            .bind(key.key.as_str())
            .bind(STATE_IN_FLIGHT)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn sweep(&self, now: SystemTime) -> Result<u64, IdempotencyError> {
        let done = sqlx::query("DELETE FROM mbr_idempotency WHERE expires_at <= $1")
            .bind(ts(now))
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_round_trip_through_json() {
        let headers = vec![
            (
                http::header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            ),
            (http::header::ETAG, HeaderValue::from_static("\"v1\"")),
        ];
        assert_eq!(decode_headers(Some(encode_headers(&headers))), headers);
        assert_eq!(decode_headers(None), vec![]);
    }
}
