//! The notify trigger against Postgres (035 T016).
#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use sqlx::postgres::PgListener;

use mbr_feed_postgres::{Error, install_notify_trigger};

#[tokio::test]
#[ignore = "needs Docker (make test-integration)"]
async fn one_insert_statement_notifies_once() {
    let db = common::fresh_db("feed_trigger").await;
    install_notify_trigger(&db.pool, "events", "events_wake")
        .await
        .unwrap();
    let mut listener = PgListener::connect_with(&db.pool).await.unwrap();
    listener.listen("events_wake").await.unwrap();

    db.insert(&vec![1; 500]).await;
    let first = listener.recv().await.unwrap();
    assert_eq!((first.channel(), first.payload()), ("events_wake", ""));
    db.insert(&[2]).await;
    listener.recv().await.unwrap();
    assert!(
        listener.next_buffered().is_none(),
        "a 500-row insert sent one notification"
    );
}

#[tokio::test]
#[ignore = "needs Docker (make test-integration)"]
async fn bad_names_are_refused_before_any_sql() {
    let db = common::fresh_db("feed_trigger_names").await;
    let err = install_notify_trigger(&db.pool, "events; DROP TABLE events", "c")
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Identifier(_)), "{err}");
    db.insert(&[1]).await;
}
