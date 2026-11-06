//! `GraphqlAppBuilder::flags` puts the request's flag snapshot in every operation (US4).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::unused_async,
    clippy::unused_async_trait_impl
)]

use std::sync::Arc;

use async_graphql::{Context, EmptySubscription, Object, Schema};
use mbr_flags::axum::{FlagsLayer, FlagsSnapshot};
use mbr_flags::{FlagStore, MemSource, impl_flags};
use mbr_graphql_axum::GraphqlApp;
use mbr_testkit_http::{RequestBuilderExt as _, request, send};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
struct GFlags {
    flag_on: bool,
}
impl_flags!(GFlags);

struct Query;

#[Object]
impl Query {
    async fn flag_on(&self, ctx: &Context<'_>) -> async_graphql::Result<bool> {
        Ok(ctx.data::<FlagsSnapshot<GFlags>>()?.flag_on)
    }
}

struct Mutation;

#[Object]
impl Mutation {
    /// Flip the flag in the store mid-request.
    async fn flip(&self, ctx: &Context<'_>) -> async_graphql::Result<bool> {
        let (mem, store) = ctx.data::<(MemSource, Arc<FlagStore<GFlags>>)>()?;
        mem.set("flag_on", true);
        store.reload().await?;
        Ok(true)
    }
}

async fn setup(layer: bool) -> (axum::Router, MemSource, Arc<FlagStore<GFlags>>) {
    let mem = MemSource::new();
    let store = FlagStore::<GFlags>::builder()
        .source(mem.clone())
        .finish()
        .await
        .unwrap();
    let schema =
        Schema::build(Query, Mutation, EmptySubscription).data((mem.clone(), Arc::clone(&store)));
    let router = GraphqlApp::builder(schema)
        .flags(Arc::clone(&store))
        .finish()
        .unwrap()
        .router();
    let router = if layer {
        router.layer(FlagsLayer::new(Arc::clone(&store)))
    } else {
        router
    };
    (router, mem, store)
}

async fn post(app: &axum::Router, body: &Value) -> Value {
    send::<Value>(app, request("POST", "/graphql").json(body))
        .await
        .1
}

#[tokio::test]
async fn resolvers_read_the_snapshot() {
    let (app, mem, store) = setup(true).await;
    assert_eq!(
        post(&app, &json!({"query": "{ flagOn }"})).await["data"]["flagOn"],
        false
    );
    mem.set("flag_on", true);
    store.reload().await.unwrap();
    assert_eq!(
        post(&app, &json!({"query": "{ flagOn }"})).await["data"]["flagOn"],
        true
    );
}

#[tokio::test]
async fn one_snapshot_per_request_with_layer() {
    let (app, _mem, _store) = setup(true).await;
    let body = post(
        &app,
        &json!([{"query": "mutation { flip }"}, {"query": "{ flagOn }"}]),
    )
    .await;
    assert_eq!(body[0]["data"]["flip"], true, "{body}");
    assert_eq!(
        body[1]["data"]["flagOn"], false,
        "layer snapshot is stable for the request: {body}"
    );
    let body = post(&app, &json!({"query": "{ flagOn }"})).await;
    assert_eq!(body["data"]["flagOn"], true, "next request sees the reload");
}

#[tokio::test]
async fn store_snapshot_without_layer() {
    let (app, mem, store) = setup(false).await;
    mem.set("flag_on", true);
    store.reload().await.unwrap();
    assert_eq!(
        post(&app, &json!({"query": "{ flagOn }"})).await["data"]["flagOn"],
        true
    );
}
