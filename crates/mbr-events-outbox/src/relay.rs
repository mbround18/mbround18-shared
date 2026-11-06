//! The relay: claim pending rows with `FOR UPDATE SKIP LOCKED`, publish, mark, commit.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use mbr_config::{Lookup, ProcessEnv, Resolver};
use mbr_events_core::{Backoff, DynPublisher, EventsError, HeaderMap, RawEnvelope};
use mbr_store_core::Result;
use mbr_store_postgres::ResultExt as _;
use mbr_testkit::Clock;
use sqlx::types::Json;
use sqlx::{PgConnection, PgPool};
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use tracing::{Instrument as _, error, info_span, warn};
use uuid::Uuid;

use crate::enqueue::map_sql;

/// Longest `last_error` stored.
const MAX_ERROR_CHARS: usize = 1024;

/// Relay tuning; see `contracts/nats-config.md` for the `OUTBOX_*` variables.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelayConfig {
    /// Rows claimed per pass (`OUTBOX_BATCH_SIZE`, default 100).
    pub batch_size: u32,
    /// Time between passes when nothing wakes the relay (`OUTBOX_POLL_INTERVAL`, default 1s).
    pub poll_interval: Duration,
    /// Delay table indexed by attempt (`OUTBOX_BACKOFF`, default `1s,5s,30s,2m,10m`).
    pub backoff: Backoff,
    /// Attempts before a row is marked failed (`OUTBOX_MAX_ATTEMPTS`, default 10).
    pub max_attempts: u32,
    /// Pending rows above which [`crate::OutboxHealth`] reports `Degraded`
    /// (`OUTBOX_BACKLOG_THRESHOLD`, default 1000).
    pub backlog_threshold: u64,
    /// Bound on one `publish_raw` (`OUTBOX_PUBLISH_TIMEOUT`, default 5s).
    pub publish_timeout: Duration,
}

impl Default for RelayConfig {
    fn default() -> Self {
        Self {
            batch_size: 100,
            poll_interval: Duration::from_secs(1),
            backoff: Backoff::default(),
            max_attempts: 10,
            backlog_threshold: 1000,
            publish_timeout: Duration::from_secs(5),
        }
    }
}

impl RelayConfig {
    /// Read `OUTBOX_*` from the process environment.
    ///
    /// # Errors
    /// [`EventsError::Config`] naming the variable that did not parse.
    pub fn from_env() -> mbr_events_core::Result<Self> {
        Self::from_lookup(ProcessEnv)
    }

    /// Read `OUTBOX_*` from any [`Lookup`] (a `HashMap` in tests, clap args, a file overlay).
    ///
    /// # Errors
    /// As [`Self::from_env`].
    pub fn from_lookup<L: Lookup>(lookup: L) -> mbr_events_core::Result<Self> {
        let r = Resolver::from_lookup(lookup);
        let d = Self::default();
        let cfg = Self {
            batch_size: parse_or(&r, "OUTBOX_BATCH_SIZE", d.batch_size)?,
            poll_interval: duration_or(&r, "OUTBOX_POLL_INTERVAL", d.poll_interval)?,
            backoff: parse_or(&r, "OUTBOX_BACKOFF", d.backoff)?,
            max_attempts: parse_or(&r, "OUTBOX_MAX_ATTEMPTS", d.max_attempts)?,
            backlog_threshold: parse_or(&r, "OUTBOX_BACKLOG_THRESHOLD", d.backlog_threshold)?,
            publish_timeout: duration_or(&r, "OUTBOX_PUBLISH_TIMEOUT", d.publish_timeout)?,
        };
        cfg.validate()?;
        Ok(cfg)
    }

    /// Reject zero sizes and attempts.
    ///
    /// # Errors
    /// [`EventsError::Config`].
    pub fn validate(&self) -> mbr_events_core::Result<()> {
        if self.batch_size == 0 {
            return Err(EventsError::config("OUTBOX_BATCH_SIZE must be at least 1"));
        }
        if self.max_attempts == 0 {
            return Err(EventsError::config(
                "OUTBOX_MAX_ATTEMPTS must be at least 1",
            ));
        }
        if self.poll_interval.is_zero() {
            return Err(EventsError::config("OUTBOX_POLL_INTERVAL must be positive"));
        }
        Ok(())
    }
}

fn parse_or<L: Lookup, T: std::str::FromStr>(
    r: &Resolver<L>,
    name: &str,
    default: T,
) -> mbr_events_core::Result<T> {
    r.string_opt(name)
        .map_err(|e| EventsError::config(e.to_string()))?
        .map_or(Ok(default), |text| {
            text.trim()
                .parse()
                .map_err(|_| EventsError::config(format!("{name} is not valid")))
        })
}

fn duration_or<L: Lookup>(
    r: &Resolver<L>,
    name: &str,
    default: Duration,
) -> mbr_events_core::Result<Duration> {
    r.string_opt(name)
        .map_err(|e| EventsError::config(e.to_string()))?
        .map_or(Ok(default), |text| {
            mbr_config::types::duration::parse(&text)
                .map_err(|_| EventsError::config(format!("{name} is not a duration like 5s or 2m")))
        })
}

/// What one pass did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RelayReport {
    /// Rows published and marked `sent_at`.
    pub sent: u64,
    /// Rows that reached `max_attempts` in this pass.
    pub failed: u64,
    /// Pending rows after commit (including ones not yet due).
    pub remaining: u64,
}

/// Wakes the relay task for an immediate pass (call after `tx.commit()`).
#[derive(Clone, Debug, Default)]
pub struct RelayWaker(Arc<Notify>);

impl RelayWaker {
    /// Trigger a pass now. Cheap; coalesces when the relay is already running.
    pub fn wake(&self) {
        self.0.notify_one();
    }
}

/// A claimed row, in the shape the publish step needs.
#[derive(sqlx::FromRow)]
struct Claimed {
    id: Uuid,
    subject: String,
    headers: Json<HeaderMap>,
    payload: Vec<u8>,
    attempts: i32,
}

impl fmt::Debug for Claimed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Claimed")
            .field("id", &self.id)
            .field("subject", &self.subject)
            .field("attempts", &self.attempts)
            .finish_non_exhaustive()
    }
}

/// One relay pass: claim up to `cfg.batch_size` due rows in a transaction, publish each through
/// `publisher` (bounded by `cfg.publish_timeout`), record the outcome, commit.
///
/// Two concurrent passes never claim the same row (`SKIP LOCKED`); a crashed pass releases its
/// rows with the aborted transaction. Publish failures are recorded on the row, not returned.
///
/// # Errors
/// `StoreError` when the database is unavailable or the table is missing.
pub async fn relay_once(
    pool: &PgPool,
    publisher: &dyn DynPublisher,
    cfg: &RelayConfig,
    clock: &dyn Clock,
) -> Result<RelayReport> {
    let span = info_span!(
        "outbox.relay",
        db.system = "postgresql",
        events_outbox_sent_total = tracing::field::Empty,
        events_outbox_failed_total = tracing::field::Empty,
        events_outbox_backlog = tracing::field::Empty,
    );
    async {
        let now: DateTime<Utc> = clock.now().into();
        let mut tx = pool.begin().await.classify()?;
        let claimed: Vec<Claimed> = sqlx::query_as(
            "SELECT id, subject, headers, payload, attempts FROM mbr_outbox \
             WHERE sent_at IS NULL AND failed_at IS NULL AND next_attempt_at <= $1 \
             ORDER BY created_at LIMIT $2 FOR UPDATE SKIP LOCKED",
        )
        .bind(now)
        .bind(i64::from(cfg.batch_size))
        .fetch_all(&mut *tx)
        .await
        .map_err(map_sql)?;

        let mut report = RelayReport::default();
        for row in claimed {
            match publish_row(publisher, &row, cfg.publish_timeout).await {
                Ok(()) => {
                    mark_sent(&mut tx, row.id, now).await?;
                    report.sent += 1;
                }
                Err(err) => {
                    if mark_failed(&mut tx, &row, &err, cfg, now).await? {
                        report.failed += 1;
                    }
                }
            }
        }
        tx.commit().await.classify()?;
        report.remaining = pending_count(pool).await?;
        let span = tracing::Span::current();
        span.record("events_outbox_sent_total", report.sent);
        span.record("events_outbox_failed_total", report.failed);
        span.record("events_outbox_backlog", report.remaining);
        Ok(report)
    }
    .instrument(span)
    .await
}

async fn publish_row(
    publisher: &dyn DynPublisher,
    row: &Claimed,
    timeout: Duration,
) -> mbr_events_core::Result<()> {
    let raw = RawEnvelope::from_body(bytes::Bytes::from(row.payload.clone()))?;
    if raw.id != row.id {
        return Err(EventsError::other(format!(
            "stored body id {} does not match row id {}",
            raw.id, row.id
        )));
    }
    let Json(headers) = &row.headers;
    match tokio::time::timeout(timeout, publisher.dyn_publish_raw(raw, headers.clone())).await {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(e)) => Err(e),
        Err(_) => Err(EventsError::Timeout(timeout)),
    }
}

async fn mark_sent(conn: &mut PgConnection, id: Uuid, now: DateTime<Utc>) -> Result<()> {
    sqlx::query("UPDATE mbr_outbox SET sent_at = $2 WHERE id = $1")
        .bind(id)
        .bind(now)
        .execute(conn)
        .await
        .map_err(map_sql)?;
    Ok(())
}

/// Record a failed attempt; returns `true` when the row just became `failed`.
async fn mark_failed(
    conn: &mut PgConnection,
    row: &Claimed,
    err: &EventsError,
    cfg: &RelayConfig,
    now: DateTime<Utc>,
) -> Result<bool> {
    let attempts = u32::try_from(row.attempts).unwrap_or(0).saturating_add(1);
    let detail: String = err.to_string().chars().take(MAX_ERROR_CHARS).collect();
    if attempts >= cfg.max_attempts {
        sqlx::query(
            "UPDATE mbr_outbox SET attempts = $2, failed_at = $3, last_error = $4 WHERE id = $1",
        )
        .bind(row.id)
        .bind(i32::try_from(attempts).unwrap_or(i32::MAX))
        .bind(now)
        .bind(&detail)
        .execute(conn)
        .await
        .map_err(map_sql)?;
        error!(
            outbox.id = %row.id,
            subject = %row.subject,
            attempts,
            error = %detail,
            "outbox: giving up on message"
        );
        return Ok(true);
    }
    let delay =
        chrono::Duration::from_std(cfg.backoff.delay(attempts)).unwrap_or(chrono::Duration::MAX);
    let next = now
        .checked_add_signed(delay)
        .unwrap_or(DateTime::<Utc>::MAX_UTC);
    sqlx::query(
        "UPDATE mbr_outbox SET attempts = $2, next_attempt_at = $3, last_error = $4 WHERE id = $1",
    )
    .bind(row.id)
    .bind(i32::try_from(attempts).unwrap_or(i32::MAX))
    .bind(next)
    .bind(&detail)
    .execute(conn)
    .await
    .map_err(map_sql)?;
    warn!(
        outbox.id = %row.id,
        subject = %row.subject,
        attempts,
        error = %detail,
        "outbox: publish failed; will retry"
    );
    Ok(false)
}

/// Pending rows in the table.
pub(crate) async fn pending_count(pool: &PgPool) -> Result<u64> {
    let n: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM mbr_outbox WHERE sent_at IS NULL AND failed_at IS NULL",
    )
    .fetch_one(pool)
    .await
    .map_err(map_sql)?;
    Ok(u64::try_from(n).unwrap_or_default())
}

/// Run [`relay_once`] on a timer, on demand and once more on shutdown.
///
/// A pass runs every `poll_interval`, whenever the returned [`RelayWaker`] fires, and a final
/// time after `shutdown` is cancelled. Database errors are logged and retried next tick; the
/// task never exits on its own. Several replicas may run it concurrently.
#[must_use = "the relay stops when the JoinHandle is dropped"]
pub fn spawn_relay(
    pool: PgPool,
    publisher: Arc<dyn DynPublisher>,
    cfg: RelayConfig,
    clock: Arc<dyn Clock>,
    shutdown: CancellationToken,
) -> (JoinHandle<()>, RelayWaker) {
    let waker = RelayWaker::default();
    let notify = Arc::clone(&waker.0);
    let handle = tokio::spawn(async move {
        let mut interval = tokio::time::interval(cfg.poll_interval);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                biased;
                () = shutdown.cancelled() => break,
                () = notify.notified() => {}
                _ = interval.tick() => {}
            }
            pass(&pool, publisher.as_ref(), &cfg, clock.as_ref()).await;
        }
        // Finish what arrived during the last pass before reporting stopped.
        pass(&pool, publisher.as_ref(), &cfg, clock.as_ref()).await;
    });
    (handle, waker)
}

async fn pass(pool: &PgPool, publisher: &dyn DynPublisher, cfg: &RelayConfig, clock: &dyn Clock) {
    loop {
        match relay_once(pool, publisher, cfg, clock).await {
            // Keep draining while a full batch came back; stop when the table is quiet.
            Ok(r) if r.sent + r.failed >= u64::from(cfg.batch_size) && r.remaining > 0 => {}
            Ok(_) => return,
            Err(e) => {
                warn!(error = %e, "outbox: relay pass failed; retrying next tick");
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn lookup(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn defaults_match_the_contract() {
        let cfg = RelayConfig::from_lookup(HashMap::<String, String>::new()).unwrap();
        assert_eq!(cfg, RelayConfig::default());
        assert_eq!(cfg.batch_size, 100);
        assert_eq!(cfg.poll_interval, Duration::from_secs(1));
        assert_eq!(cfg.max_attempts, 10);
        assert_eq!(cfg.backlog_threshold, 1000);
        assert_eq!(cfg.publish_timeout, Duration::from_secs(5));
        assert_eq!(cfg.backoff, Backoff::default());
    }

    #[test]
    fn overrides_parse() {
        let cfg = RelayConfig::from_lookup(lookup(&[
            ("OUTBOX_BATCH_SIZE", "7"),
            ("OUTBOX_POLL_INTERVAL", "250ms"),
            ("OUTBOX_BACKOFF", "100ms,2s"),
            ("OUTBOX_MAX_ATTEMPTS", "3"),
            ("OUTBOX_BACKLOG_THRESHOLD", "5"),
            ("OUTBOX_PUBLISH_TIMEOUT", "1s"),
        ]))
        .unwrap();
        assert_eq!(cfg.batch_size, 7);
        assert_eq!(cfg.poll_interval, Duration::from_millis(250));
        assert_eq!(cfg.backoff.delay(2), Duration::from_secs(2));
        assert_eq!(cfg.max_attempts, 3);
        assert_eq!(cfg.backlog_threshold, 5);
        assert_eq!(cfg.publish_timeout, Duration::from_secs(1));
    }

    #[test]
    fn bad_values_name_the_variable() {
        for (k, v) in [
            ("OUTBOX_BATCH_SIZE", "0"),
            ("OUTBOX_BATCH_SIZE", "many"),
            ("OUTBOX_POLL_INTERVAL", "soon"),
            ("OUTBOX_BACKOFF", "1s,later"),
            ("OUTBOX_MAX_ATTEMPTS", "0"),
            ("OUTBOX_PUBLISH_TIMEOUT", "-1"),
        ] {
            let err = RelayConfig::from_lookup(lookup(&[(k, v)])).unwrap_err();
            assert!(
                matches!(&err, EventsError::Config(m) if m.contains(k)),
                "{k}={v}: {err}"
            );
        }
    }

    #[test]
    fn waker_is_cheap_and_cloneable() {
        let w = RelayWaker::default();
        let w2 = w.clone();
        w.wake();
        w2.wake();
        assert!(format!("{w:?}").contains("RelayWaker"));
    }
}
