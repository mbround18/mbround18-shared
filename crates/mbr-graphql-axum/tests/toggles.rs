//! Introspection switch: builder > `GRAPHQL_INTROSPECTION` > debug-build default (US1).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::collections::HashMap;

use mbr_graphql_axum::{GraphqlApp, GraphqlError};
use support::{first_code, query, schema};

const INTROSPECT: &str = "{ __schema { queryType { name } } }";

fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn app(lookup: HashMap<String, String>, explicit: Option<bool>) -> axum::Router {
    let mut b = GraphqlApp::builder(schema()).lookup(lookup);
    if let Some(on) = explicit {
        b = b.introspection(on);
    }
    b.finish().unwrap().router()
}

#[tokio::test]
async fn env_off_rejects_with_introspection_disabled() {
    for off in ["false", "0", "FALSE"] {
        let (status, body) = query(
            &app(env(&[("GRAPHQL_INTROSPECTION", off)]), None),
            INTROSPECT,
        )
        .await;
        assert_eq!(status, 200);
        assert_eq!(first_code(&body), "INTROSPECTION_DISABLED", "{body}");
        assert!(body["data"].is_null(), "{body}");
    }
    let (_, body) = query(
        &app(env(&[("GRAPHQL_INTROSPECTION", "false")]), None),
        "{ __type(name: \"Query\") { name } }",
    )
    .await;
    assert_eq!(first_code(&body), "INTROSPECTION_DISABLED", "{body}");
}

#[tokio::test]
async fn env_on_allows() {
    for on in ["true", "1", "True"] {
        let (_, body) = query(
            &app(env(&[("GRAPHQL_INTROSPECTION", on)]), None),
            INTROSPECT,
        )
        .await;
        assert_eq!(
            body["data"]["__schema"]["queryType"]["name"], "Query",
            "{body}"
        );
    }
}

#[tokio::test]
async fn default_follows_build_profile() {
    let (_, body) = query(&app(env(&[]), None), INTROSPECT).await;
    if cfg!(debug_assertions) {
        assert_eq!(
            body["data"]["__schema"]["queryType"]["name"], "Query",
            "{body}"
        );
    } else {
        assert_eq!(first_code(&body), "INTROSPECTION_DISABLED", "{body}");
    }
}

#[tokio::test]
async fn builder_wins_over_env() {
    let (_, body) = query(
        &app(env(&[("GRAPHQL_INTROSPECTION", "false")]), Some(true)),
        INTROSPECT,
    )
    .await;
    assert_eq!(
        body["data"]["__schema"]["queryType"]["name"], "Query",
        "{body}"
    );
    let (_, body) = query(
        &app(env(&[("GRAPHQL_INTROSPECTION", "true")]), Some(false)),
        INTROSPECT,
    )
    .await;
    assert_eq!(first_code(&body), "INTROSPECTION_DISABLED", "{body}");
}

#[tokio::test]
async fn unknown_field_is_bad_request_not_introspection() {
    let (_, body) = query(
        &app(env(&[("GRAPHQL_INTROSPECTION", "false")]), None),
        "{ nope }",
    )
    .await;
    assert_eq!(first_code(&body), "BAD_REQUEST", "{body}");
}

#[test]
fn garbage_is_config_error() {
    for var in ["GRAPHQL_INTROSPECTION", "GRAPHQL_PLAYGROUND"] {
        let err = GraphqlApp::builder(schema())
            .lookup(env(&[(var, "maybe")]))
            .finish()
            .unwrap_err();
        assert!(
            matches!(err, GraphqlError::Config { var: v, .. } if v == var),
            "{err}"
        );
        assert!(!err.to_string().contains("maybe"));
    }
}

#[tokio::test]
async fn introspection_through_fragments_is_refused() {
    let app = app(env(&[("GRAPHQL_INTROSPECTION", "false")]), None);
    let (_, body) = query(
        &app,
        "query { ...F } fragment F on Query { __schema { queryType { name } } }",
    )
    .await;
    assert_eq!(first_code(&body), "INTROSPECTION_DISABLED", "{body}");
    let (_, body) = query(
        &app,
        "{ ... on Query { __type(name: \"Query\") { name } } }",
    )
    .await;
    assert_eq!(first_code(&body), "INTROSPECTION_DISABLED", "{body}");
    let (_, body) = query(&app, "{ __typename ping }").await;
    assert_eq!(
        body["data"]["ping"], "pong",
        "__typename stays allowed: {body}"
    );
}
