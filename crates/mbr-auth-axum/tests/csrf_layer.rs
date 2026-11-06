//! T030: `CsrfLayer` gates every unsafe method behind a session and the CSRF rules.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{fixture, get, json, login, post};
use http::StatusCode;
use http::header::{COOKIE, ORIGIN};
use mbr_auth_axum::CSRF_HEADER;
use mbr_testkit_http::oneshot;

#[tokio::test]
async fn safe_methods_pass_without_a_session() {
    let fx = fixture(true, |b| b);
    let res = oneshot(&fx.app, get("/api/optional")).await;
    assert_eq!(res.status(), StatusCode::OK);
    let res = oneshot(
        &fx.app,
        http::Request::head("/api/optional")
            .body(axum::body::Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
}

#[tokio::test]
async fn mutation_without_session_is_401() {
    let fx = fixture(true, |b| b);
    let res = oneshot(&fx.app, post("/api/mutate")).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(json(&res)["code"], "unauthenticated");
}

#[tokio::test]
async fn mutation_with_foreign_origin_is_403() {
    let fx = fixture(true, |b| b);
    let jar = login(&fx, "alice", "code-1").await;
    let mut req = post("/api/mutate");
    req.headers_mut()
        .insert(COOKIE, jar.cookie_header().unwrap());
    req.headers_mut()
        .insert(ORIGIN, "https://evil.example".parse().unwrap());
    let res = oneshot(&fx.app, req).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(json(&res)["code"], "csrf_rejected");
}

#[tokio::test]
async fn mutation_with_cross_site_fetch_metadata_is_403() {
    let fx = fixture(true, |b| b);
    let jar = login(&fx, "alice", "code-1").await;
    let mut req = post("/api/mutate");
    req.headers_mut()
        .insert(COOKIE, jar.cookie_header().unwrap());
    req.headers_mut()
        .insert("sec-fetch-site", "cross-site".parse().unwrap());
    let res = oneshot(&fx.app, req).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn mutation_without_token_or_origin_is_403() {
    let fx = fixture(true, |b| b);
    let jar = login(&fx, "alice", "code-1").await;
    let mut req = post("/api/mutate");
    req.headers_mut()
        .insert(COOKIE, jar.cookie_header().unwrap());
    let res = oneshot(&fx.app, req).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(json(&res)["code"], "csrf_rejected");
}

#[tokio::test]
async fn mutation_with_token_passes_and_exposes_session() {
    let fx = fixture(true, |b| b);
    let jar = login(&fx, "alice", "code-1").await;
    let mut req = post("/api/mutate");
    for (k, v) in jar.headers() {
        req.headers_mut().insert(k.unwrap(), v);
    }
    let res = oneshot(&fx.app, req).await;
    assert_eq!(res.status(), StatusCode::OK, "{:?}", res.body());
    assert_eq!(
        res.body().as_ref(),
        format!("{}#alice", common::ISSUER).as_bytes()
    );
}

#[tokio::test]
async fn same_origin_without_token_passes_unless_required() {
    let fx = fixture(true, |b| b);
    let jar = login(&fx, "alice", "code-1").await;
    let mut req = post("/api/mutate");
    req.headers_mut()
        .insert(COOKIE, jar.cookie_header().unwrap());
    req.headers_mut()
        .insert(ORIGIN, common::ORIGIN.parse().unwrap());
    let res = oneshot(&fx.app, req).await;
    assert_eq!(res.status(), StatusCode::OK);

    let strict = fixture(true, |b| b.require_csrf_token(true));
    let jar = login(&strict, "alice", "code-1").await;
    let mut req = post("/api/mutate");
    req.headers_mut()
        .insert(COOKIE, jar.cookie_header().unwrap());
    req.headers_mut()
        .insert(ORIGIN, common::ORIGIN.parse().unwrap());
    let res = oneshot(&strict.app, req).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    let mut req = post("/api/mutate");
    req.headers_mut()
        .insert(COOKIE, jar.cookie_header().unwrap());
    req.headers_mut()
        .insert(ORIGIN, common::ORIGIN.parse().unwrap());
    req.headers_mut()
        .insert(CSRF_HEADER, "wrong".parse().unwrap());
    let res = oneshot(&strict.app, req).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
}
