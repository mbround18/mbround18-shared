//! T033: the `JobQueue` conformance suite against `PgJobQueue` in a throwaway schema of the
//! shared Postgres container (`make test-integration`).
#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use chrono::{DateTime, Utc};
use mbr_config::types::DatabaseConfig;
use mbr_store_postgres::jobs::{JOBS_MIGRATION, PgJobQueue};
use mbr_store_postgres::{Backoff, Job, JobId, JobQueue, PgStore, Result, SchemaHarness};
use mbr_store_testkit::containers;
use mbr_store_testkit::{FakeClock, job_queue_conformance};

/// Keeps the container and the schema alive for as long as the queue is in use: the container
/// stops on the last `Arc<Postgres>` drop and the harness drops its schema on `Drop`.
struct Keep {
    _pg: Arc<containers::Postgres>,
    _store: PgStore,
    harness: SchemaHarness,
}

#[derive(Clone)]
struct HeldQueue {
    inner: PgJobQueue<serde_json::Value, FakeClock>,
    keep: Arc<Keep>,
}

impl JobQueue for HeldQueue {
    type Payload = serde_json::Value;

    async fn enqueue(
        &self,
        kind: &str,
        payload: serde_json::Value,
        run_at: Option<DateTime<Utc>>,
    ) -> Result<JobId> {
        self.inner.enqueue(kind, payload, run_at).await
    }

    async fn claim(
        &self,
        kinds: &[&str],
        lease: Duration,
    ) -> Result<Option<Job<serde_json::Value>>> {
        self.inner.claim(kinds, lease).await
    }

    async fn complete(&self, id: JobId) -> Result<()> {
        self.inner.complete(id).await
    }

    async fn fail(&self, id: JobId, backoff: Backoff, reason: &str) -> Result<()> {
        self.inner.fail(id, backoff, reason).await
    }
}

async fn pg_job_queue() -> (HeldQueue, FakeClock) {
    let pg = containers::postgres().await.expect("postgres container");
    let mut cfg = DatabaseConfig::new(pg.url.clone());
    cfg.owner_url = Some(pg.owner_url.clone());
    cfg.app_role = Some(pg.app_role.clone());
    cfg.max_connections = 8;
    let store = PgStore::connect(cfg).await.expect("connect");
    let harness = SchemaHarness::new(&store).await.expect("schema");
    sqlx::raw_sql(JOBS_MIGRATION)
        .execute(harness.pool())
        .await
        .expect("jobs table");
    let clock = FakeClock::new(SystemTime::now());
    let inner = PgJobQueue::with_clock(harness.pool().clone(), clock.clone());
    let queue = HeldQueue {
        inner,
        keep: Arc::new(Keep {
            _pg: pg,
            _store: store,
            harness,
        }),
    };
    (queue, clock)
}

job_queue_conformance!(|| async { pg_job_queue().await }, ignore);

#[tokio::test]
#[ignore = "needs Docker; run via `make test-integration`"]
async fn custom_table_and_last_error_are_recorded() {
    let (queue, _clock) = pg_job_queue().await;
    let pool = queue.inner.table().to_owned();
    assert_eq!(pool, "mbr_jobs");
    let renamed = PgJobQueue::<serde_json::Value, FakeClock>::with_clock(
        queue.keep.harness.pool().clone(),
        FakeClock::epoch(),
    )
    .with_table("other_jobs")
    .unwrap();
    assert_eq!(renamed.table(), "other_jobs");
    assert!(
        PgJobQueue::<serde_json::Value, FakeClock>::with_clock(
            queue.keep.harness.pool().clone(),
            FakeClock::epoch()
        )
        .with_table("Bad;Name")
        .is_err()
    );

    let id = queue
        .enqueue("x", serde_json::json!({ "n": 1 }), None)
        .await
        .unwrap();
    let job = queue
        .claim(&[], Duration::from_secs(30))
        .await
        .unwrap()
        .unwrap();
    queue
        .fail(job.id, Backoff::default(), "disk full")
        .await
        .unwrap();
    let last: Option<String> = sqlx::query_scalar("SELECT last_error FROM mbr_jobs WHERE id = $1")
        .bind(id.0)
        .fetch_one(queue.keep.harness.pool())
        .await
        .unwrap();
    assert_eq!(last.as_deref(), Some("disk full"));
}
