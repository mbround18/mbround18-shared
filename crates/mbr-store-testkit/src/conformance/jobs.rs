//! `JobQueue` contract rows.

use std::collections::BTreeSet;
use std::fmt::Debug;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use mbr_store_core::{Backoff, JobId, JobQueue, StoreError};
use mbr_testkit::{Clock, FakeClock};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::json;
use tokio::sync::Barrier;

/// Bounds every row needs on the payload type.
pub trait TestPayload:
    Serialize + DeserializeOwned + PartialEq + Debug + Clone + Send + Sync
{
}
impl<P: Serialize + DeserializeOwned + PartialEq + Debug + Clone + Send + Sync> TestPayload for P {}

/// Bounds the concurrency row needs on the queue.
pub trait TestQueue: JobQueue + Clone + Send + Sync + 'static {}
impl<Q: JobQueue + Clone + Send + Sync + 'static> TestQueue for Q {}

fn payload<P: TestPayload>(n: u64) -> P {
    serde_json::from_value(json!({ "n": n })).expect("payload type accepts {\"n\": u64}")
}

fn now(clock: &FakeClock) -> DateTime<Utc> {
    DateTime::<Utc>::from(clock.now())
}

const LEASE: Duration = Duration::from_secs(30);

/// Run every row against fresh queues from `factory`.
pub async fn job_queue_suite<Q, F, Fut>(factory: F)
where
    Q: TestQueue,
    Q::Payload: TestPayload,
    F: Fn() -> Fut,
    Fut: Future<Output = (Q, FakeClock)>,
{
    macro_rules! run {
        ($($case:ident),* $(,)?) => { $( { let (q, k) = factory().await; $case(&q, &k).await; } )* };
    }
    run!(
        enqueue_claim_complete,
        claim_respects_available_at,
        lease_expiry_makes_job_claimable_again,
        fail_applies_backoff_and_increments_attempts,
        claim_filters_by_kind,
        concurrent_claimers_never_share_a_job,
        complete_unknown_is_not_found,
    );
}

/// The happy path: a claimed job is invisible to others and gone after `complete`.
pub async fn enqueue_claim_complete<Q: TestQueue>(queue: &Q, _clock: &FakeClock)
where
    Q::Payload: TestPayload,
{
    let p: Q::Payload = payload(1);
    let id = queue
        .enqueue("email", p.clone(), None)
        .await
        .expect("enqueue");
    let job = queue
        .claim(&["email"], LEASE)
        .await
        .expect("claim")
        .expect("one job");
    assert_eq!(job.id, id);
    assert_eq!(job.kind, "email");
    assert_eq!(job.payload, p);
    assert_eq!(job.attempts, 0);
    assert!(
        queue
            .claim(&["email"], LEASE)
            .await
            .expect("claim 2")
            .is_none()
    );
    queue.complete(id).await.expect("complete");
    let err = queue.complete(id).await.expect_err("second complete");
    assert!(matches!(err, StoreError::NotFound), "got {err:?}");
    assert!(
        queue
            .claim(&["email"], LEASE)
            .await
            .expect("claim 3")
            .is_none()
    );
}

/// A job scheduled for later is not claimable until then.
pub async fn claim_respects_available_at<Q: TestQueue>(queue: &Q, clock: &FakeClock)
where
    Q::Payload: TestPayload,
{
    let run_at = now(clock) + chrono::Duration::seconds(60);
    queue
        .enqueue("later", payload::<Q::Payload>(1), Some(run_at))
        .await
        .expect("enqueue");
    assert!(queue.claim(&[], LEASE).await.expect("claim").is_none());
    clock.advance(Duration::from_secs(61));
    let job = queue
        .claim(&[], LEASE)
        .await
        .expect("claim")
        .expect("claimable now");
    assert_eq!(job.kind, "later");
    assert_eq!(job.available_at.timestamp(), run_at.timestamp());
}

/// Once the lease lapses without `complete`/`fail`, another worker can claim the job.
pub async fn lease_expiry_makes_job_claimable_again<Q: TestQueue>(queue: &Q, clock: &FakeClock)
where
    Q::Payload: TestPayload,
{
    let id = queue
        .enqueue("slow", payload::<Q::Payload>(1), None)
        .await
        .expect("enqueue");
    let lease = Duration::from_secs(10);
    let first = queue.claim(&[], lease).await.expect("claim").expect("job");
    assert_eq!(first.id, id);
    assert!(queue.claim(&[], lease).await.expect("claim 2").is_none());
    clock.advance(Duration::from_secs(11));
    let again = queue
        .claim(&[], lease)
        .await
        .expect("claim 3")
        .expect("re-claimable");
    assert_eq!(again.id, id);
    assert_eq!(again.attempts, 0, "lease expiry is not a failure");
}

/// `fail` increments `attempts` and delays the job by the backoff for that attempt.
pub async fn fail_applies_backoff_and_increments_attempts<Q: TestQueue>(
    queue: &Q,
    clock: &FakeClock,
) where
    Q::Payload: TestPayload,
{
    let backoff = Backoff {
        base: Duration::from_secs(10),
        max: Duration::from_secs(60),
        factor: 2.0,
    };
    let id = queue
        .enqueue("flaky", payload::<Q::Payload>(1), None)
        .await
        .expect("enqueue");
    let job = queue.claim(&[], LEASE).await.expect("claim").expect("job");
    queue.fail(job.id, backoff, "boom").await.expect("fail 1");
    assert!(
        queue.claim(&[], LEASE).await.expect("claim").is_none(),
        "no backoff applied"
    );
    clock.advance(Duration::from_secs(9));
    assert!(
        queue.claim(&[], LEASE).await.expect("claim").is_none(),
        "backoff too short"
    );
    clock.advance(Duration::from_secs(2));
    let job = queue
        .claim(&[], LEASE)
        .await
        .expect("claim")
        .expect("after 10 s");
    assert_eq!(job.id, id);
    assert_eq!(job.attempts, 1);

    queue
        .fail(job.id, backoff, "boom again")
        .await
        .expect("fail 2");
    clock.advance(Duration::from_secs(11));
    assert!(
        queue.claim(&[], LEASE).await.expect("claim").is_none(),
        "second delay is 20 s"
    );
    clock.advance(Duration::from_secs(10));
    let job = queue
        .claim(&[], LEASE)
        .await
        .expect("claim")
        .expect("after 20 s");
    assert_eq!(job.attempts, 2);
    queue.complete(job.id).await.expect("complete");
    let err = queue
        .fail(id, backoff, "late")
        .await
        .expect_err("fail completed");
    assert!(matches!(err, StoreError::NotFound), "got {err:?}");
}

/// `claim` only takes the requested kinds; an empty list takes any.
pub async fn claim_filters_by_kind<Q: TestQueue>(queue: &Q, _clock: &FakeClock)
where
    Q::Payload: TestPayload,
{
    queue
        .enqueue("alpha", payload::<Q::Payload>(1), None)
        .await
        .expect("enqueue a");
    queue
        .enqueue("beta", payload::<Q::Payload>(2), None)
        .await
        .expect("enqueue b");
    assert!(
        queue
            .claim(&["gamma"], LEASE)
            .await
            .expect("claim")
            .is_none()
    );
    let b = queue
        .claim(&["beta", "gamma"], LEASE)
        .await
        .expect("claim")
        .expect("beta");
    assert_eq!(b.kind, "beta");
    let a = queue
        .claim(&[], LEASE)
        .await
        .expect("claim")
        .expect("alpha");
    assert_eq!(a.kind, "alpha");
    assert!(queue.claim(&[], LEASE).await.expect("claim").is_none());
}

/// Four workers draining ten jobs at once never see the same job twice.
pub async fn concurrent_claimers_never_share_a_job<Q: TestQueue>(queue: &Q, _clock: &FakeClock)
where
    Q::Payload: TestPayload,
{
    let mut ids = BTreeSet::new();
    for i in 0..10u64 {
        ids.insert(
            queue
                .enqueue("work", payload::<Q::Payload>(i), None)
                .await
                .expect("enqueue"),
        );
    }
    let barrier = Arc::new(Barrier::new(4));
    let mut workers = Vec::new();
    for _ in 0..4 {
        let queue = queue.clone();
        let barrier = Arc::clone(&barrier);
        workers.push(tokio::spawn(async move {
            barrier.wait().await;
            let mut mine = Vec::new();
            while let Some(job) = queue.claim(&["work"], LEASE).await.expect("claim") {
                mine.push(job.id);
                tokio::task::yield_now().await;
            }
            mine
        }));
    }
    let mut all = Vec::new();
    for w in workers {
        all.extend(w.await.expect("join"));
    }
    assert_eq!(all.len(), 10, "jobs claimed: {all:?}");
    let distinct: BTreeSet<JobId> = all.iter().copied().collect();
    assert_eq!(distinct, ids, "a job was shared or lost");
}

/// `complete` / `fail` on an unknown id are `NotFound`.
pub async fn complete_unknown_is_not_found<Q: TestQueue>(queue: &Q, _clock: &FakeClock)
where
    Q::Payload: TestPayload,
{
    let err = queue.complete(JobId::new()).await.expect_err("complete");
    assert!(matches!(err, StoreError::NotFound), "got {err:?}");
    let err = queue
        .fail(JobId::new(), Backoff::default(), "x")
        .await
        .expect_err("fail");
    assert!(matches!(err, StoreError::NotFound), "got {err:?}");
}
