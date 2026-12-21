#![allow(clippy::unwrap_used, clippy::expect_used)]
//! `ScopeGuard` and `GrantContext` (research R19).

mod common;

use std::sync::Arc;

use async_graphql::{EmptyMutation, EmptySubscription, Object, Schema};
use mbr_auth_server::graphql::{GrantContext, ScopeGuard};
use mbr_auth_server::{GrantIdentity, ScopeSet};
use mbr_graphql_axum::RequestContext;
use serde_json::json;

struct Query;

#[Object]
impl Query {
    async fn version(&self) -> &str {
        "1.0"
    }

    #[graphql(guard = "ScopeGuard::new(\"lore:read\")")]
    async fn lore(&self, ctx: &async_graphql::Context<'_>) -> String {
        format!("lore for {}", ctx.data_unchecked::<GrantIdentity>().subject)
    }

    #[graphql(guard = "ScopeGuard::new(\"admin\")")]
    async fn secrets(&self) -> &str {
        "s"
    }
}

fn who(scopes: &str) -> GrantIdentity {
    let clock = common::clock();
    let authz = common::server(&clock);
    GrantIdentity::for_tests(
        "alice",
        ScopeSet::parse(scopes).unwrap(),
        Arc::clone(authz.catalog()),
    )
}

async fn run(who: Option<GrantIdentity>) -> async_graphql::Response {
    let schema = Schema::new(Query, EmptyMutation, EmptySubscription);
    let mut req = async_graphql::Request::new("{ version lore secrets }");
    if let Some(w) = who {
        req = req.data(w);
    }
    schema.execute(req).await
}

#[tokio::test]
async fn guards_refuse_per_field() {
    let res = run(Some(who("lore:write"))).await;
    let data = res.data.clone().into_json().unwrap();
    assert_eq!(data["version"], "1.0");
    assert_eq!(data["lore"], "lore for alice", "write includes read");
    assert_eq!(res.errors.len(), 1);
    let ext = serde_json::to_value(&res.errors[0].extensions).unwrap();
    assert_eq!(
        ext,
        json!({ "code": "INSUFFICIENT_SCOPE", "scopes": ["admin"] })
    );
}

#[tokio::test]
async fn no_caller_is_unauthenticated() {
    let res = run(None).await;
    assert_eq!(res.errors.len(), 2);
    let ext = serde_json::to_value(&res.errors[0].extensions).unwrap();
    assert_eq!(ext["code"], "UNAUTHENTICATED");
}

#[tokio::test]
async fn every_guard_scope_is_declared() {
    run(Some(who("admin"))).await;
    let clock = common::clock();
    let authz = common::server(&clock);
    for scope in ScopeGuard::declared() {
        assert!(authz.catalog().contains(&scope), "{scope} is not declared");
    }
}

#[test]
fn context_copies_the_identity() {
    let (mut parts, ()) = axum::http::Request::new(()).into_parts();
    parts.extensions.insert(who("lore:read"));
    let req = GrantContext.extend(&parts, async_graphql::Request::new("{ version }"));
    assert!(
        req.data
            .get(&std::any::TypeId::of::<GrantIdentity>())
            .is_some()
    );
}
