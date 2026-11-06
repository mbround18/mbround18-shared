//! `DefaultContext`, app `RequestContext`s and `RequestCache` (US1).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use async_graphql::Request;
use http::request::Parts;
use mbr_graphql_axum::{GraphqlApp, RequestContext};
use serde_json::json;
use support::{PrincipalContext, TestPrincipal, inject, post, query, schema};

fn app() -> axum::Router {
    GraphqlApp::builder(schema())
        .request_context(PrincipalContext)
        .finish()
        .unwrap()
        .router()
}

#[tokio::test]
async fn principal_and_request_id_reach_resolvers() {
    let app = inject(app(), Some("req-1"), Some("alice"));
    let (_, body) = query(&app, "{ whoAmI requestId }").await;
    assert_eq!(body["data"]["whoAmI"], "alice", "{body}");
    assert_eq!(body["data"]["requestId"], "req-1");
}

#[tokio::test]
async fn nothing_is_invented_without_layers() {
    let (_, body) = query(&app(), "{ whoAmI requestId }").await;
    assert!(body["data"]["whoAmI"].is_null(), "{body}");
    assert!(body["data"]["requestId"].is_null(), "{body}");
}

#[tokio::test]
async fn one_cache_per_operation() {
    let app = app();
    let (_, body) = query(&app, "{ a: cached b: cached }").await;
    assert_eq!(body["data"]["a"], body["data"]["b"], "{body}");

    let (_, body) = post(
        &app,
        &json!([{ "query": "{ cached }" }, { "query": "{ cached }" }]),
    )
    .await;
    let batch = body.as_array().expect("batch response is an array");
    assert_eq!(batch.len(), 2);
    assert_ne!(
        batch[0]["data"]["cached"], batch[1]["data"]["cached"],
        "{body}"
    );
}

struct Overwrite;
impl RequestContext for Overwrite {
    fn extend(&self, _: &Parts, req: Request) -> Request {
        req
    }
    async fn extend_async(&self, _: &Parts, req: Request) -> Request {
        tokio::task::yield_now().await;
        req.data(TestPrincipal("bob".to_owned()))
    }
}

#[tokio::test]
async fn contexts_run_in_order_and_async() {
    let app = GraphqlApp::builder(schema())
        .request_context(PrincipalContext)
        .request_context(Overwrite)
        .finish()
        .unwrap()
        .router();
    let app = inject(app, None, Some("alice"));
    let (_, body) = query(&app, "{ whoAmI }").await;
    assert_eq!(body["data"]["whoAmI"], "bob", "{body}");
}

#[tokio::test]
async fn single_request_answers_with_an_object() {
    let (status, body) = post(&app(), &json!({ "query": "{ ping }" })).await;
    assert_eq!(status, 200);
    assert_eq!(body["data"]["ping"], "pong");
    let (_, body) = post(&app(), &json!([{ "query": "{ ping }" }])).await;
    assert!(body.is_array(), "{body}");
}
