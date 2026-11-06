//! GraphQL extensions and `classify` (feature `graphql`).
#![cfg(feature = "graphql")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::unused_async,
    clippy::unused_async_trait_impl
)]

use async_graphql::{
    EmptyMutation, EmptySubscription, ErrorExtensions as _, Object, Schema, Value,
};
use mbr_errors::{ApiError, RequestId, graphql, request_id};
use mbr_testkit_http::capture_logs;
use tracing::Level;

struct Query;

#[Object]
#[allow(clippy::unused_async, clippy::unused_async_trait_impl)]
impl Query {
    async fn deny(&self) -> async_graphql::Result<i32> {
        Err(ApiError::forbidden("forbidden", "nope").extend())
    }
    async fn boom(&self) -> async_graphql::Result<i32> {
        Err("stack trace here".into())
    }
}

fn schema() -> Schema<Query, EmptyMutation, EmptySubscription> {
    Schema::new(Query, EmptyMutation, EmptySubscription)
}

fn ext<'a>(resp: &'a async_graphql::Response, key: &str) -> Option<&'a Value> {
    resp.errors[0].extensions.as_ref().and_then(|e| e.get(key))
}

#[tokio::test]
async fn api_error_extensions() {
    let resp = schema().execute("{ deny }").await;
    assert_eq!(resp.errors.len(), 1);
    assert_eq!(resp.errors[0].message, "nope");
    assert_eq!(ext(&resp, "code"), Some(&Value::from("forbidden")));
    assert_eq!(ext(&resp, "status"), Some(&Value::from(403)));
    assert_eq!(ext(&resp, "requestId"), None);

    let resp = request_id::scope(RequestId("g1".into()), schema().execute("{ deny }")).await;
    assert_eq!(ext(&resp, "requestId"), Some(&Value::from("g1")));
    // Already classified: passes through untouched.
    let resp = graphql::classify(resp);
    assert_eq!(resp.errors[0].message, "nope");
    assert_eq!(ext(&resp, "code"), Some(&Value::from("forbidden")));
}

#[tokio::test]
async fn classify_hides_unclassified_errors() {
    let logs = capture_logs();
    let resp = schema().execute("{ boom }").await;
    assert_eq!(resp.errors[0].message, "stack trace here");
    let resp = request_id::scope(RequestId("g2".into()), async { graphql::classify(resp) }).await;
    assert_eq!(resp.errors[0].message, "internal server error");
    assert_eq!(ext(&resp, "code"), Some(&Value::from("internal")));
    assert_eq!(ext(&resp, "status"), Some(&Value::from(500)));
    assert_eq!(ext(&resp, "requestId"), Some(&Value::from("g2")));
    logs.assert_once(Level::ERROR, "stack trace here");
    assert_eq!(
        logs.find(Level::ERROR, "stack trace here").unwrap().message,
        "unclassified graphql error"
    );
}
