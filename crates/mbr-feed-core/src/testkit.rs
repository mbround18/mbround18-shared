//! Checks every [`EventSource`] adapter runs (feature `testkit`).
#![allow(clippy::expect_used)] // A test helper: a failed read is a failed check.

use std::future::Future;

use crate::{EventSource, Stamped};

/// Run the source checks against an empty `source`. `insert(n)` must commit `n` new rows with
/// ascending ids, stamped by the source's own clock; `batch` is the source's batch size.
///
/// Checks: `high_water` is 0 when empty and the newest id after inserts; reads return rows
/// strictly after the cursor, ascending, at most one batch; `now` is not before any row's
/// stamp.
///
/// # Panics
/// On the first check that fails.
pub async fn source_conformance<S, F, Fut>(source: &S, mut insert: F, batch: usize)
where
    S: EventSource,
    F: FnMut(usize) -> Fut,
    Fut: Future<Output = ()>,
{
    assert_eq!(source.high_water().await.expect("high_water on empty"), 0);
    assert_eq!(source.poll(0).await.expect("poll on empty").rows.len(), 0);

    insert(3).await;
    let high = source.high_water().await.expect("high_water");
    let read = source.poll(0).await.expect("poll");
    let ids: Vec<i64> = read.rows.iter().map(|r| r.stamp().id).collect();
    assert_eq!(ids.len(), 3, "{ids:?}");
    assert!(
        ids.windows(2).all(|w| w[0] < w[1]),
        "not ascending: {ids:?}"
    );
    assert_eq!(ids.last().copied(), Some(high));
    for row in &read.rows {
        assert!(read.now >= row.stamp().at, "now is before a row's stamp");
    }

    let after_first = source.poll(ids[0]).await.expect("poll after first");
    let rest: Vec<i64> = after_first.rows.iter().map(|r| r.stamp().id).collect();
    assert_eq!(rest, ids[1..].to_vec());
    assert!(
        source
            .poll(high)
            .await
            .expect("poll after high")
            .rows
            .is_empty()
    );

    insert(batch + 2).await;
    let capped = source.poll(high).await.expect("poll capped");
    assert_eq!(
        capped.rows.len(),
        batch,
        "a read must stop at the batch size"
    );
    assert!(capped.rows.iter().all(|r| r.stamp().id > high));
}
