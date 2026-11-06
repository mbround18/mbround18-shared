//! Fixture schema and helpers shared by the integration tests.
#![allow(
    clippy::unused_async_trait_impl,
    clippy::diverging_sub_expression,
    dead_code,
    unreachable_pub,
    unreachable_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::unused_async
)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use async_graphql::{Context, ErrorExtensions as _, Object, Schema, SchemaBuilder, Subscription};
use axum::Router;
use axum::extract::Request;
use futures::Stream;
use http::request::Parts;
use http::{Method, StatusCode};
use mbr_errors::{ApiError, RequestId};
use mbr_graphql_axum::{RequestCache, RequestContext};
use mbr_testkit_http::{RequestBuilderExt as _, request, send};
use serde_json::{Value, json};

/// Stand-in for 006's principal, put in request extensions by [`inject`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestPrincipal(pub String);

pub struct Node;

#[Object]
impl Node {
    async fn child(&self) -> Self {
        Self
    }
    async fn leaf(&self) -> i32 {
        1
    }
}

#[derive(async_graphql::SimpleObject)]
pub struct Item {
    pub id: i32,
}

static CACHE_FILLS: AtomicUsize = AtomicUsize::new(0);

pub struct Query;

#[Object]
impl Query {
    async fn ping(&self) -> &'static str {
        "pong"
    }

    async fn nested(&self) -> Node {
        Node
    }

    #[graphql(complexity = "n * 10")]
    async fn expensive(&self, n: usize) -> Vec<Item> {
        (0..i32::try_from(n).unwrap_or(0))
            .map(|id| Item { id })
            .collect()
    }

    async fn not_found(&self) -> async_graphql::Result<Option<String>> {
        Err(ApiError::not_found("not_found", "no such user").extend())
    }

    async fn boom_anyhow(&self) -> async_graphql::Result<Option<String>> {
        Err(anyhow::anyhow!("db password=hunter2 rejected").into())
    }

    async fn boom_panic(&self) -> Option<String> {
        panic!("resolver panicked")
    }

    async fn who_am_i(&self, ctx: &Context<'_>) -> Option<String> {
        ctx.data_opt::<TestPrincipal>().map(|p| p.0.clone())
    }

    /// The same number for every call within one operation; a new one per operation.
    async fn cached(&self, ctx: &Context<'_>) -> async_graphql::Result<usize> {
        let cache = ctx.data::<RequestCache>()?;
        Ok(cache.get_or_insert_with(|| CACHE_FILLS.fetch_add(1, Ordering::SeqCst) + 1))
    }

    async fn request_id(&self, ctx: &Context<'_>) -> Option<String> {
        ctx.data_opt::<RequestId>().map(|id| id.0.clone())
    }
}

pub struct Mutation;

#[Object]
impl Mutation {
    async fn noop(&self) -> bool {
        true
    }
}

pub struct Subscription;

#[Subscription]
impl Subscription {
    async fn ticks(&self, n: i32) -> impl Stream<Item = i32> {
        futures::stream::iter(1..=n).then(|i| async move {
            tokio::time::sleep(Duration::from_millis(5)).await;
            i
        })
    }

    /// Principal (from `RequestContext` or the init hook) and the per-operation cache.
    async fn whoami(&self, ctx: &Context<'_>) -> impl Stream<Item = String> {
        let who = ctx
            .data_opt::<TestPrincipal>()
            .map_or_else(|| "anonymous".to_owned(), |p| p.0.clone());
        let cached = ctx.data_opt::<RequestCache>().is_some();
        futures::stream::once(async move { format!("{who} cache={cached}") })
    }
}

use futures::StreamExt as _;

pub type TestSchema = Schema<Query, Mutation, Subscription>;

#[must_use]
pub fn schema() -> SchemaBuilder<Query, Mutation, Subscription> {
    Schema::build(Query, Mutation, Subscription)
}

/// Copies [`TestPrincipal`] from request extensions into each operation.
pub struct PrincipalContext;

impl RequestContext for PrincipalContext {
    fn extend(&self, parts: &Parts, req: async_graphql::Request) -> async_graphql::Request {
        match parts.extensions.get::<TestPrincipal>() {
            Some(p) => req.data(p.clone()),
            None => req,
        }
    }
}

/// Wrap `router` in a layer that inserts a [`RequestId`] and/or [`TestPrincipal`], as 005 and
/// 006 would.
pub fn inject(router: Router, id: Option<&str>, principal: Option<&str>) -> Router {
    let id = id.map(RequestId::from);
    let principal = principal.map(|p| TestPrincipal(p.to_owned()));
    router.layer(axum::middleware::map_request(move |mut req: Request| {
        let id = id.clone();
        let principal = principal.clone();
        async move {
            if let Some(id) = id {
                req.extensions_mut().insert(id);
            }
            if let Some(p) = principal {
                req.extensions_mut().insert(p);
            }
            req
        }
    }))
}

/// `POST /graphql` with `body`.
pub async fn post(app: &Router, body: &Value) -> (StatusCode, Value) {
    send(app, request(Method::POST, "/graphql").json(body)).await
}

/// `POST /graphql` with `{ "query": query }`.
pub async fn query(app: &Router, query: &str) -> (StatusCode, Value) {
    post(app, &json!({ "query": query })).await
}

/// `{ nested { child { … leaf } } }` with `depth` levels of selection sets.
#[must_use]
pub fn deep_query(depth: usize) -> String {
    assert!(depth >= 2);
    let mut q = String::from("leaf");
    for _ in 0..depth - 2 {
        q = format!("child {{ {q} }}");
    }
    format!("{{ nested {{ {q} }} }}")
}

/// `errors[0].extensions.code`.
#[must_use]
pub fn first_code(body: &Value) -> &str {
    body["errors"][0]["extensions"]["code"]
        .as_str()
        .unwrap_or_default()
}
