#![allow(clippy::unwrap_used, clippy::expect_used)]
//! SC-008: every surface gives the same answer for the same caller. The action is "write lore"
//! (`lore:write`); `admin` includes it, `lore:read` does not.

mod common;
mod support;

use std::sync::Arc;

use async_graphql::{EmptyMutation, EmptySubscription, Object, Schema};
use axum::Router;
use axum::body::Body;
use axum::routing::post;
use common::*;
use mbr_auth_server::graphql::{GrantContext, ScopeGuard};
use mbr_auth_server::mcp::{McpApp, Scoped, ToolCatalog, ToolScopes};
use mbr_auth_server::{AuthorizationServer, GrantIdentity};
use mbr_graphql_axum::RequestContext;
use mbr_mcp_http::{HttpConfig, Layers, MountTable};
use secrecy::ExposeSecret;
use support::lore::*;

struct Query;

#[Object]
impl Query {
    #[graphql(guard = "ScopeGuard::new(\"lore:write\")")]
    async fn write(&self) -> &str {
        "written"
    }
}

async fn via_mcp_http(app: &Router, token: Option<&str>) -> bool {
    let Ok(s) = session(app, "/mcp", token).await else {
        return false;
    };
    let (status, _, reply) = send(app, "/mcp", token, &s, &call("write")).await;
    status == 200 && reply["result"]["content"][0]["text"] == "written"
}

async fn via_scoped(app: &Router, token: Option<&str>) -> bool {
    via_mcp_http(app, token).await
}

async fn via_route(app: &Router, token: Option<&str>) -> bool {
    let mut b = mbr_testkit_http::request("POST", "/api/lore");
    if let Some(t) = token {
        b = b.header("authorization", format!("Bearer {t}"));
    }
    let (status, _, _) = mbr_testkit_http::send_raw(app, b.body(Body::empty()).unwrap()).await;
    status == 200
}

async fn via_graphql(authz: &AuthorizationServer, token: Option<&str>) -> bool {
    let who = match token {
        Some(t) => authz
            .verify(&secrecy::SecretString::from(t.to_owned()), &resource())
            .await
            .ok(),
        None => None,
    };
    let (mut parts, ()) = axum::http::Request::new(()).into_parts();
    if let Some(w) = who {
        parts.extensions.insert(w);
    }
    let req = GrantContext.extend(&parts, async_graphql::Request::new("{ write }"));
    let res = Schema::new(Query, EmptyMutation, EmptySubscription)
        .execute(req)
        .await;
    res.errors.is_empty()
}

#[tokio::test]
async fn same_answer_everywhere() {
    let clock = clock();
    let authz = server(&clock);
    let mcp = McpApp::builder(&authz)
        .server("/mcp", Lore::new)
        .finish()
        .unwrap();
    let scopes = Arc::new(ToolScopes::from_tools(&Lore::tools(), authz.catalog()).unwrap());
    let scoped_app = MountTable::new(HttpConfig::default())
        .add("/mcp", move || {
            Scoped::new(Lore::new(), Arc::clone(&scopes))
        })
        .unwrap()
        .layers(Layers {
            auth: Some(authz.bearer(&resource())),
            ..Layers::default()
        })
        .into_router()
        .unwrap();
    let rest = Router::new()
        .route("/api/lore", post(|_: GrantIdentity| async { "written" }))
        .route_layer(authz.require_scope("lore:write"))
        .layer(authz.bearer(&resource()));

    let mut callers = vec![("none", None, false)];
    for (scope, allowed) in [("lore:read", false), ("lore:write", true), ("admin", true)] {
        let (_, t) = tokens(&authz, &format!("user-{scope}"), Some(scope)).await;
        callers.push((
            scope,
            Some(t.access_token.expose_secret().to_owned()),
            allowed,
        ));
    }
    for (name, token, allowed) in callers {
        let t = token.as_deref();
        let got = [
            ("mcp_http", via_mcp_http(&mcp, t).await),
            ("mcp_server", via_scoped(&scoped_app, t).await),
            ("route", via_route(&rest, t).await),
            ("graphql", via_graphql(&authz, t).await),
        ];
        for (surface, ok) in got {
            assert_eq!(ok, allowed, "{name} on {surface}");
        }
    }
}
