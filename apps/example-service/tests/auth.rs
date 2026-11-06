//! The login journey through the example router, in memory, against the `FakeProvider`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::body::Body;
use example_service::{app_with_auth, auth};
use http::header::LOCATION;
use http::{Request, StatusCode};
use mbr_auth_testkit::{ClaimsBuilder, FakeProvider, SessionJar, SystemClock};
use mbr_health::Readiness;
use serde_json::Value;
use url::Url;

const ORIGIN: &str = "https://app.example";
const ISSUER: &str = "https://idp.example/realms/demo";

fn fixture() -> (FakeProvider, axum::Router) {
    let fake = FakeProvider::new(Url::parse(ISSUER).unwrap(), Arc::new(SystemClock));
    let state = auth::state(fake.clone(), Url::parse(ORIGIN).unwrap()).expect("auth state");
    (fake, app_with_auth(Readiness::flags(&[]), &state))
}

fn location(res: &http::Response<bytes::Bytes>) -> Url {
    let raw = res.headers().get(LOCATION).unwrap().to_str().unwrap();
    Url::parse(raw)
        .or_else(|_| Url::parse(ORIGIN).unwrap().join(raw))
        .unwrap()
}

#[tokio::test]
async fn me_requires_login_and_points_at_it() {
    let (_, app) = fixture();
    let mut jar = SessionJar::new();
    let res = jar.get(&app, "/api/me").await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let body: Value = serde_json::from_slice(res.body()).unwrap();
    assert_eq!(body["code"], "unauthenticated");
    assert_eq!(body["loginUrl"], "/auth/login");

    // Public routes are untouched.
    let res = jar.get(&app, "/api/hello").await;
    assert_eq!(res.status(), StatusCode::OK);
    let res = jar.get(&app, "/healthz").await;
    assert_eq!(res.status(), StatusCode::OK);
}

#[tokio::test]
async fn login_journey() {
    let (fake, app) = fixture();
    let mut jar = SessionJar::new();

    let started = jar.get(&app, "/auth/login?return_to=/app").await;
    assert_eq!(started.status(), StatusCode::SEE_OTHER);
    let authorize = location(&started);
    assert_eq!(authorize.origin(), Url::parse(ISSUER).unwrap().origin());
    let state = authorize
        .query_pairs()
        .find(|(k, _)| k == "state")
        .unwrap()
        .1
        .into_owned();

    fake.stage_code(
        "code-1",
        ClaimsBuilder::new("alice")
            .email("alice@example.com")
            .name("Alice")
            .build(),
    );
    let back = jar
        .get(&app, &format!("/auth/callback?code=code-1&state={state}"))
        .await;
    assert_eq!(back.status(), StatusCode::SEE_OTHER, "{:?}", back.body());
    assert_eq!(location(&back).path(), "/app");
    assert!(jar.cookie("__Host-session").is_some());
    assert!(jar.csrf().is_some());

    let res = jar.get(&app, "/api/me").await;
    assert_eq!(res.status(), StatusCode::OK);
    let body: Value = serde_json::from_slice(res.body()).unwrap();
    assert_eq!(body["userId"], format!("{ISSUER}#alice"));
    assert_eq!(body["email"], "alice@example.com");
    assert_eq!(body["displayName"], "Alice");

    let res = jar.get(&app, "/auth/me").await;
    assert_eq!(res.status(), StatusCode::OK);
    let body: Value = serde_json::from_slice(res.body()).unwrap();
    assert_eq!(body["provider"], "fake");
    assert_eq!(body["csrfToken"], jar.csrf().unwrap());

    // A mutation without the CSRF token is refused by the layer before any handler runs.
    let mut req = Request::post("/auth/logout").body(Body::empty()).unwrap();
    req.headers_mut()
        .insert(http::header::COOKIE, jar.cookie_header().unwrap());
    let res = jar.send(&app, req).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    let mut req = Request::post("/auth/logout").body(Body::empty()).unwrap();
    *req.headers_mut() = jar.headers();
    let res = jar.send(&app, req).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&res).path(), "/realms/demo/logout");
    assert!(jar.cookies().is_empty(), "{:?}", jar.cookies());

    let res = jar.get(&app, "/api/me").await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn auth_is_off_without_oidc_issuer() {
    struct Empty;
    impl mbr_config::Lookup for Empty {
        fn get(&self, _: &str) -> Option<String> {
            None
        }
        fn vars(&self) -> Vec<(String, String)> {
            Vec::new()
        }
    }
    assert!(auth::from_env(&Empty).await.unwrap().is_none());
}

#[tokio::test]
async fn oidc_issuer_without_public_origin_is_a_config_error() {
    struct OnlyIssuer;
    impl mbr_config::Lookup for OnlyIssuer {
        fn get(&self, key: &str) -> Option<String> {
            (key == "OIDC_ISSUER").then(|| ISSUER.to_owned())
        }
        fn vars(&self) -> Vec<(String, String)> {
            vec![("OIDC_ISSUER".to_owned(), ISSUER.to_owned())]
        }
    }
    let err = auth::from_env(&OnlyIssuer).await.expect_err("must fail");
    assert!(err.to_string().contains("PUBLIC_ORIGIN"), "{err}");
}
