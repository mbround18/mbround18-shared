//! The committed SDL matches the code; bless with `EXAMPLE_SCHEMA_BLESS=1` (`make schema-bless`).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;

use axum::http::StatusCode;
use example_service::{flags, schema};
use mbr_flags::axum::FlagsLayer;
use mbr_testkit_http::{get_bytes, request, send_raw};

const SDL_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../packages/contracts/schema.graphql"
);

#[test]
fn committed_sdl_matches_the_schema() {
    if let Err(e) = mbr_graphql_axum::contract::bless_or_assert(
        SDL_PATH,
        &schema::sdl(),
        "EXAMPLE_SCHEMA_BLESS",
    ) {
        panic!("{e}");
    }
}

#[test]
fn build_hash_is_the_hash_of_the_committed_sdl() {
    let committed = std::fs::read_to_string(SDL_PATH).unwrap();
    let hash = mbr_graphql_axum::contract::CanonicalSdl::parse(&committed)
        .unwrap()
        .hash_hex();
    assert_eq!(hash, env!("CONTRACT_SDL_HASH"));
}

async fn app(env: &[(&str, &str)]) -> axum::Router {
    let env: HashMap<String, String> = env
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    let store = flags::store(env).await.unwrap();
    axum::Router::new()
        .route("/api/flags", axum::routing::get(flags::handler))
        .merge(schema::router(store.clone()).unwrap())
        .layer(FlagsLayer::new(store))
}

#[tokio::test]
async fn schema_hash_route_and_header() {
    let app = app(&[]).await;
    let (status, _, body) = get_bytes(&app, "/graphql/schema-hash").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(&body[..], env!("CONTRACT_SDL_HASH").as_bytes());

    let (status, headers, body) = send_raw(
        &app,
        request("POST", "/graphql")
            .header("content-type", "application/json")
            .body(r#"{"query":"{ greeting }"}"#.into())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["x-contract-hash"], env!("CONTRACT_SDL_HASH"));
    let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(body["data"]["greeting"], "hello");
}

#[tokio::test]
async fn flags_reach_the_resolver_and_the_handler() {
    let app = app(&[("FLAG_GREETING", "hi"), ("FLAG_NEW_CHECKOUT", "true")]).await;
    let (_, _, body) = send_raw(
        &app,
        request("POST", "/graphql")
            .header("content-type", "application/json")
            .body(r#"{"query":"{ greeting }"}"#.into())
            .unwrap(),
    )
    .await;
    let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(body["data"]["greeting"], "hi");
    let (status, _, body) = get_bytes(&app, "/api/flags").await;
    assert_eq!(status, StatusCode::OK);
    let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(body["new_checkout"], true);
}

#[test]
fn bless_is_refused_under_ci() {
    let env: HashMap<String, String> = [
        ("EXAMPLE_SCHEMA_BLESS".into(), "1".into()),
        ("CI".into(), "true".into()),
    ]
    .into();
    let err = mbr_graphql_axum::contract::bless_or_assert_with(
        SDL_PATH,
        "type Query { x: Int }",
        "EXAMPLE_SCHEMA_BLESS",
        &env,
    )
    .unwrap_err();
    assert!(matches!(
        err,
        mbr_graphql_axum::contract::ContractError::BlessInCi { .. }
    ));
}

#[tokio::test]
async fn me_is_null_when_login_is_off() {
    let app = app(&[]).await;
    let (status, _, body) = send_raw(
        &app,
        request("POST", "/graphql")
            .header("content-type", "application/json")
            .body(r#"{"query":"{ me { userId } }"}"#.into())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(body["data"]["me"], serde_json::Value::Null);
    assert!(body.get("errors").is_none(), "{body}");
}
