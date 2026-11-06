//! T030: the four routes end to end against the in-process `FakeProvider`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{claims, fixture, json, location, login, post};
use http::StatusCode;
use http::header::{CACHE_CONTROL, SET_COOKIE};
use mbr_auth_testkit::SessionJar;
use mbr_testkit_http::oneshot;
use url::Url;

#[tokio::test]
async fn login_redirects_to_the_provider_and_sanitises_return_to() {
    let fx = fixture(true, |b| b);
    let mut jar = SessionJar::new();
    let res = jar
        .get(&fx.app, "/auth/login?return_to=//evil.example/x")
        .await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert_eq!(res.headers().get(CACHE_CONTROL).unwrap(), "no-store");
    let authorize = Url::parse(&location(&res)).unwrap();
    assert_eq!(authorize.path(), "/realms/test/authorize");
    let q: std::collections::HashMap<_, _> = authorize.query_pairs().into_owned().collect();
    assert_eq!(q["response_type"], "code");
    assert_eq!(q["client_id"], fx.fake.client_id());
    assert_ne!(q["state"], "");
    assert_ne!(q["nonce"], "");
    assert_eq!(q["code_challenge_method"], "S256");
    assert!(jar.cookies().is_empty(), "login sets no cookies");

    // The sanitised return path is honoured at the callback.
    fx.fake.stage_code("c", claims("alice"));
    let back = jar
        .get(
            &fx.app,
            &format!("/auth/callback?code=c&state={}", q["state"]),
        )
        .await;
    assert_eq!(back.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&back), "/");
}

#[tokio::test]
async fn callback_sets_both_cookies() {
    let fx = fixture(true, |b| b);
    let mut jar = SessionJar::new();
    let started = jar.get(&fx.app, "/auth/login?return_to=/dash").await;
    let authorize = Url::parse(&location(&started)).unwrap();
    let state = authorize
        .query_pairs()
        .find(|(k, _)| k == "state")
        .unwrap()
        .1
        .into_owned();
    fx.fake.stage_code("c1", claims("alice"));
    let back = jar
        .get(&fx.app, &format!("/auth/callback?code=c1&state={state}"))
        .await;
    assert_eq!(back.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&back), "/dash");
    let set: Vec<String> = back
        .headers()
        .get_all(SET_COOKIE)
        .iter()
        .map(|v| v.to_str().unwrap().to_owned())
        .collect();
    assert_eq!(set.len(), 2, "{set:?}");
    assert!(set[0].starts_with("__Host-session="));
    assert!(set[0].contains("HttpOnly; Secure; SameSite=Lax; Max-Age=28800"));
    assert!(set[1].starts_with("__Host-session-csrf="));
    assert!(set[1].contains("Secure; SameSite=Strict"));
    assert!(!set[1].contains("HttpOnly"));
    assert!(jar.cookie("__Host-session").is_some());
    assert!(jar.csrf().is_some());
}

#[tokio::test]
async fn me_reports_the_session() {
    let fx = fixture(true, |b| b);
    let mut jar = login(&fx, "alice", "code-1").await;
    let res = jar.get(&fx.app, "/auth/me").await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers().get(CACHE_CONTROL).unwrap(), "no-store");
    let body = json(&res);
    assert_eq!(body["identity"]["subject"], "alice");
    assert_eq!(body["identity"]["issuer"], common::ISSUER);
    assert_eq!(body["identity"]["email"], "alice@example.com");
    assert_eq!(body["identity"]["displayName"], "Test User");
    assert!(body["identity"]["roles"].is_array());
    assert!(
        body["identity"].get("claims").is_none(),
        "claims hidden by default"
    );
    assert_eq!(body["userId"], format!("{}#alice", common::ISSUER));
    assert_eq!(body["provider"], "fake");
    assert_eq!(body["scope"], "full");
    assert_eq!(body["csrfToken"], jar.csrf().unwrap());
    for key in ["createdAt", "expiresAt", "idleExpiresAt"] {
        assert!(body[key].is_string(), "{key}: {body}");
    }

    let exposed = fixture(true, |b| {
        b.routes(mbr_auth_axum::RoutePaths::default().expose_claims(true))
    });
    let mut jar = login(&exposed, "alice", "code-1").await;
    let body = json(&jar.get(&exposed.app, "/auth/me").await);
    assert_eq!(body["identity"]["claims"]["email"], "alice@example.com");
}

#[tokio::test]
async fn me_without_session_is_401() {
    let fx = fixture(true, |b| b);
    let res = oneshot(&fx.app, common::get("/auth/me")).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(json(&res)["loginUrl"], "/auth/login");
}

#[tokio::test]
async fn logout_ends_the_session_and_redirects_to_the_provider() {
    let fx = fixture(true, |b| b);
    let mut jar = login(&fx, "alice", "code-1").await;
    let mut req = post("/auth/logout");
    *req.headers_mut() = jar.headers();
    let res = jar.send(&fx.app, req).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER, "{:?}", res.body());
    let to = Url::parse(&location(&res)).unwrap();
    assert_eq!(to.path(), "/realms/test/logout");
    let q: std::collections::HashMap<_, _> = to.query_pairs().into_owned().collect();
    assert_eq!(
        q["post_logout_redirect_uri"],
        format!("{}/", common::ORIGIN)
    );
    assert!(
        jar.cookies().is_empty(),
        "both cookies cleared: {:?}",
        jar.cookies()
    );

    let res = jar.get(&fx.app, "/auth/me").await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn logout_without_provider_end_session_redirects_locally() {
    let fx = fixture(false, |b| {
        b.routes(mbr_auth_axum::RoutePaths::default().post_logout_redirect("/bye"))
    });
    let mut jar = login(&fx, "alice", "code-1").await;
    let mut req = post("/auth/logout");
    *req.headers_mut() = jar.headers();
    let res = jar.send(&fx.app, req).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&res), "/bye");
}

#[tokio::test]
async fn logout_without_session_is_401_and_clears_cookies() {
    let fx = fixture(true, |b| b);
    let res = oneshot(&fx.app, post("/auth/logout")).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(res.headers().get_all(SET_COOKIE).iter().count(), 2);
}

#[tokio::test]
async fn logout_without_csrf_is_403() {
    let fx = fixture(true, |b| b);
    let mut jar = login(&fx, "alice", "code-1").await;
    let mut req = post("/auth/logout");
    req.headers_mut()
        .insert(http::header::COOKIE, jar.cookie_header().unwrap());
    let res = jar.send(&fx.app, req).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(json(&res)["code"], "csrf_rejected");
    assert!(jar.cookie("__Host-session").is_some(), "session survives");
}

#[tokio::test]
async fn callback_rejects_bad_missing_and_replayed_state() {
    let fx = fixture(true, |b| b);
    let res = oneshot(&fx.app, common::get("/auth/callback?code=x")).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json(&res)["code"], "invalid_state");

    let res = oneshot(&fx.app, common::get("/auth/callback?code=x&state=nope")).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json(&res)["code"], "invalid_state");

    let mut jar = SessionJar::new();
    let started = jar.get(&fx.app, "/auth/login").await;
    let state = Url::parse(&location(&started))
        .unwrap()
        .query_pairs()
        .find(|(k, _)| k == "state")
        .unwrap()
        .1
        .into_owned();
    fx.fake.stage_code("c", claims("alice"));
    let ok = jar
        .get(&fx.app, &format!("/auth/callback?code=c&state={state}"))
        .await;
    assert_eq!(ok.status(), StatusCode::SEE_OTHER);
    let replay = oneshot(
        &fx.app,
        common::get(&format!("/auth/callback?code=c&state={state}")),
    )
    .await;
    assert_eq!(replay.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json(&replay)["code"], "invalid_state");
}

#[tokio::test]
async fn callback_with_idp_error_is_login_denied() {
    let fx = fixture(true, |b| b);
    let mut jar = SessionJar::new();
    let started = jar.get(&fx.app, "/auth/login").await;
    let state = Url::parse(&location(&started))
        .unwrap()
        .query_pairs()
        .find(|(k, _)| k == "state")
        .unwrap()
        .1
        .into_owned();
    let res = jar
        .get(
            &fx.app,
            &format!("/auth/callback?error=access_denied&state={state}"),
        )
        .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let body = json(&res);
    assert_eq!(body["code"], "login_denied");
    assert_eq!(body["error"], "access_denied");
    assert!(jar.cookies().is_empty());
}

#[tokio::test]
async fn callback_with_unknown_code_is_invalid_token() {
    let fx = fixture(true, |b| b);
    let mut jar = SessionJar::new();
    let started = jar.get(&fx.app, "/auth/login").await;
    let state = Url::parse(&location(&started))
        .unwrap()
        .query_pairs()
        .find(|(k, _)| k == "state")
        .unwrap()
        .1
        .into_owned();
    let res = jar
        .get(
            &fx.app,
            &format!("/auth/callback?code=unknown&state={state}"),
        )
        .await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "{:?}", res.body());
    assert_eq!(json(&res)["code"], "invalid_token");
}

#[tokio::test]
async fn login_without_provider_is_503() {
    // Builder refuses to finish without a provider, so the route-level 503 is unreachable
    // through the public API; assert the builder error instead.
    let err = mbr_auth_axum::AuthState::builder(Url::parse(common::ORIGIN).unwrap())
        .store(mbr_auth_core::MemoryAuthStore::new())
        .finish()
        .expect_err("no provider");
    assert!(
        matches!(err, mbr_auth_core::AuthError::Config(_)),
        "{err:?}"
    );
}
