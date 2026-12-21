//! Checks every [`Invalidations`] transport runs (feature `testkit`).
#![allow(clippy::expect_used)] // A test helper: a failed step is a failed check.

use std::time::Duration;

use tokio::sync::broadcast;

use crate::{Invalidations, Received};

async fn next(rx: &mut broadcast::Receiver<Received>) -> Received {
    tokio::time::timeout(Duration::from_secs(5), rx.recv())
        .await
        .expect("nothing received within 5 s")
        .expect("receiver closed")
}

/// Run the transport checks on two connected nodes, `a` and `b`. `gap` must make `a`'s
/// subscribers see [`Received::Gap`] (for Postgres, kill `a`'s listener).
///
/// Checks: a payload announced on `a` reaches `b` and comes back to `a`; namespaces are
/// separate; a gap is reported.
///
/// # Panics
/// On the first check that fails.
pub async fn invalidations_conformance<T, G, Fut>(a: &T, b: &T, gap: G)
where
    T: Invalidations,
    G: FnOnce() -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    let mut a_rx = a.subscribe("conf_one").await.expect("subscribe a");
    let mut b_rx = b.subscribe("conf_one").await.expect("subscribe b");
    let mut b_other = b.subscribe("conf_two").await.expect("subscribe b other");

    a.announce("conf_one", "v1:conf_one:payload".to_owned())
        .await
        .expect("announce");
    let sent = Received::Payload("v1:conf_one:payload".to_owned());
    assert_eq!(next(&mut b_rx).await, sent, "the other node receives it");
    assert_eq!(
        next(&mut a_rx).await,
        sent,
        "the announcer receives its own"
    );

    b.announce("conf_two", "v1:conf_two:other".to_owned())
        .await
        .expect("announce other");
    assert_eq!(
        next(&mut b_other).await,
        Received::Payload("v1:conf_two:other".to_owned())
    );
    assert!(a_rx.try_recv().is_err(), "namespaces are separate");

    gap().await;
    loop {
        if next(&mut a_rx).await == Received::Gap {
            break;
        }
    }
}
