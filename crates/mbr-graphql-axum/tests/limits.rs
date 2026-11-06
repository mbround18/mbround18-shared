//! Depth and complexity limits (US1).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::collections::HashMap;
use std::num::NonZeroUsize;

use mbr_graphql_axum::{GraphqlApp, GraphqlError, GraphqlLimits};
use support::{deep_query, first_code, query, schema};

fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn app() -> axum::Router {
    GraphqlApp::builder(schema())
        .limits(GraphqlLimits::default())
        .finish()
        .unwrap()
        .router()
}

#[test]
fn defaults_are_12_and_1000() {
    let l = GraphqlLimits::default();
    assert_eq!(l.max_depth.get(), 12);
    assert_eq!(l.max_complexity.get(), 1000);
    assert_eq!(GraphqlLimits::from_lookup(&env(&[])).unwrap(), l);
}

#[test]
fn env_overrides() {
    let l = GraphqlLimits::from_lookup(&env(&[
        ("GRAPHQL_MAX_DEPTH", "5"),
        ("GRAPHQL_MAX_COMPLEXITY", "50"),
    ]))
    .unwrap();
    assert_eq!(l.max_depth, NonZeroUsize::new(5).unwrap());
    assert_eq!(l.max_complexity, NonZeroUsize::new(50).unwrap());
}

#[test]
fn zero_negative_and_garbage_are_config_errors() {
    for (var, value) in [
        ("GRAPHQL_MAX_DEPTH", "0"),
        ("GRAPHQL_MAX_DEPTH", "abc"),
        ("GRAPHQL_MAX_DEPTH", "-1"),
        ("GRAPHQL_MAX_COMPLEXITY", "0"),
    ] {
        let err = GraphqlLimits::from_lookup(&env(&[(var, value)])).unwrap_err();
        assert!(
            matches!(err, GraphqlError::Config { var: v, .. } if v == var),
            "{var}={value}: {err}"
        );
        assert!(
            !err.to_string().contains(value) || value == "0",
            "value echoed: {err}"
        );
        let start: mbr_config::StartError = err.into();
        assert_eq!(start.exit_code(), 2);
    }
}

#[test]
fn finish_reports_bad_env() {
    let err = GraphqlApp::builder(schema())
        .lookup(env(&[("GRAPHQL_MAX_DEPTH", "0")]))
        .finish()
        .unwrap_err();
    assert!(matches!(
        err,
        GraphqlError::Config {
            var: "GRAPHQL_MAX_DEPTH",
            ..
        }
    ));
}

#[tokio::test]
async fn depth_12_runs_and_13_is_rejected() {
    let app = app();
    let (status, body) = query(&app, &deep_query(12)).await;
    assert_eq!(status, 200);
    assert!(body.get("errors").is_none(), "{body}");

    let (status, body) = query(&app, &deep_query(13)).await;
    assert_eq!(status, 200);
    assert_eq!(first_code(&body), "QUERY_TOO_DEEP", "{body}");
    assert!(body["data"].is_null());
}

#[tokio::test]
async fn complexity_over_budget_is_rejected() {
    let app = app();
    let (_, body) = query(&app, "{ expensive(n: 99) { id } }").await;
    assert!(body.get("errors").is_none(), "{body}");
    let (status, body) = query(&app, "{ expensive(n: 200) { id } }").await;
    assert_eq!(status, 200);
    assert_eq!(first_code(&body), "QUERY_TOO_COMPLEX", "{body}");
    assert!(body["data"].is_null());
}

#[tokio::test]
async fn builder_limits_win_over_env() {
    let app = GraphqlApp::builder(schema())
        .lookup(env(&[("GRAPHQL_MAX_DEPTH", "50")]))
        .limits(GraphqlLimits {
            max_depth: NonZeroUsize::new(3).unwrap(),
            ..GraphqlLimits::default()
        })
        .finish()
        .unwrap()
        .router();
    let (_, body) = query(&app, &deep_query(4)).await;
    assert_eq!(first_code(&body), "QUERY_TOO_DEEP", "{body}");
}
