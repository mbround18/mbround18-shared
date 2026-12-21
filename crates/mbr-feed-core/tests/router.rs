//! US4: rows routed by topic, lag reported, idle topics reaped (035 T026).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use mbr_feed_core::{EventSink, RouterSink, TopicRouter};
use tokio::sync::broadcast::error::{RecvError, TryRecvError};

#[test]
fn each_subscriber_gets_only_its_topic() {
    let router = TopicRouter::<&str, u32>::new(8);
    let mut a = router.subscribe("a");
    let mut a2 = router.subscribe("a");
    let mut b = router.subscribe("b");
    assert_eq!(router.publish(&"a", 1), 2);
    assert_eq!(router.publish(&"b", 2), 1);
    assert_eq!(router.publish(&"nobody", 3), 0);
    assert_eq!(
        (a.try_recv(), a2.try_recv(), b.try_recv()),
        (Ok(1), Ok(1), Ok(2))
    );
    assert_eq!(a.try_recv(), Err(TryRecvError::Empty));
    assert_eq!(router.subscriber_count(&"a"), 2);
}

#[tokio::test]
async fn a_slow_subscriber_is_told_how_far_it_fell_behind() {
    let router = TopicRouter::<u8, u32>::new(2);
    let mut slow = router.subscribe(1);
    for n in 0..5 {
        router.publish(&1, n);
    }
    assert_eq!(slow.recv().await, Err(RecvError::Lagged(3)));
    assert_eq!(slow.recv().await, Ok(3));
}

#[test]
fn reap_drops_topics_nobody_listens_to() {
    let router = TopicRouter::<u8, u32>::new(4);
    let keep = router.subscribe(1);
    drop(router.subscribe(2));
    drop(router.subscribe(3));
    assert_eq!(router.active_topics(), 3);
    assert_eq!(router.reap(), 2);
    assert_eq!(router.active_topics(), 1);
    drop(keep);
    assert_eq!(router.reap(), 1);
}

#[test]
fn router_sink_routes_by_the_topic_function() {
    let router = Arc::new(TopicRouter::<u32, (u32, &str)>::new(4));
    let mut seven = router.subscribe(7);
    let sink = RouterSink::new(Arc::clone(&router), |row: &(u32, &str)| row.0);
    assert_eq!(sink.publish((7, "hello")), 1);
    assert_eq!(sink.publish((8, "nobody")), 0);
    assert_eq!(seven.try_recv(), Ok((7, "hello")));
    drop(seven);
    assert_eq!(sink.reap(), 1);
}
