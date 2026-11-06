//! T029: `SessionUser`, `ManagementUser` and `OptionalUser`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{fixture, get, issue, json};
use http::StatusCode;
use http::header::{CACHE_CONTROL, COOKIE, SET_COOKIE};
use mbr_auth_core::SessionScope;
use mbr_testkit_http::oneshot;
use secrecy::ExposeSecret as _;

#[tokio::test]
async fn session_user_without_cookie_is_401_with_login_url() {
    let fx = fixture(true, |b| b);
    let res = oneshot(&fx.app, get("/api/me")).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(res.headers().get(CACHE_CONTROL).unwrap(), "no-store");
    assert!(res.headers().get(SET_COOKIE).is_none(), "nothing to clear");
    let body = json(&res);
    assert_eq!(body["code"], "unauthenticated");
    assert_eq!(body["loginUrl"], "/auth/login");
    assert!(
        body.get("requestId").is_none(),
        "no request-id layer → key omitted"
    );
}

#[tokio::test]
async fn stale_cookie_is_cleared_on_401() {
    let fx = fixture(true, |b| b);
    let mut req = get("/api/me");
    req.headers_mut()
        .insert(COOKIE, "__Host-session=not-a-session".parse().unwrap());
    let res = oneshot(&fx.app, req).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let cleared: Vec<_> = res
        .headers()
        .get_all(SET_COOKIE)
        .iter()
        .map(|v| v.to_str().unwrap().to_owned())
        .collect();
    assert_eq!(cleared.len(), 2, "{cleared:?}");
    assert!(cleared[0].starts_with("__Host-session=; "));
    assert!(cleared[1].starts_with("__Host-session-csrf=; "));
    assert!(cleared.iter().all(|c| c.contains("Max-Age=0")));
}

#[tokio::test]
async fn session_user_requires_full_scope() {
    let fx = fixture(true, |b| b);
    let (token, _) = issue(&fx, "alice", SessionScope::CredentialManagement).await;
    let cookie = format!("__Host-session={}", token.expose_secret());

    let mut req = get("/api/me");
    req.headers_mut().insert(COOKIE, cookie.parse().unwrap());
    let res = oneshot(&fx.app, req).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(json(&res)["code"], "insufficient_scope");

    let mut req = get("/api/manage");
    req.headers_mut().insert(COOKIE, cookie.parse().unwrap());
    let res = oneshot(&fx.app, req).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.body().as_ref(),
        format!("{}#alice", common::ISSUER).as_bytes()
    );
}

#[tokio::test]
async fn full_session_passes_session_user() {
    let fx = fixture(true, |b| b);
    let (token, session) = issue(&fx, "bob", SessionScope::Full).await;
    let mut req = get("/api/me");
    req.headers_mut().insert(
        COOKIE,
        format!("__Host-session={}", token.expose_secret())
            .parse()
            .unwrap(),
    );
    let res = oneshot(&fx.app, req).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json(&res)["user"], session.user_id.as_str());
}

#[tokio::test]
async fn optional_user_never_rejects() {
    let fx = fixture(true, |b| b);
    let res = oneshot(&fx.app, get("/api/optional")).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.body().as_ref(), b"anonymous");

    let mut req = get("/api/optional");
    req.headers_mut()
        .insert(COOKIE, "__Host-session=stale".parse().unwrap());
    let res = oneshot(&fx.app, req).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.body().as_ref(), b"anonymous");

    let (token, session) = issue(&fx, "carol", SessionScope::Full).await;
    let mut req = get("/api/optional");
    req.headers_mut().insert(
        COOKIE,
        format!("__Host-session={}", token.expose_secret())
            .parse()
            .unwrap(),
    );
    let res = oneshot(&fx.app, req).await;
    assert_eq!(res.body().as_ref(), session.user_id.as_str().as_bytes());
}

#[tokio::test]
async fn ended_session_is_rejected() {
    let fx = fixture(true, |b| b);
    let (token, session) = issue(&fx, "dave", SessionScope::Full).await;
    fx.auth
        .sessions
        .end(&session.token_hash, mbr_auth_core::EndReason::Logout)
        .await
        .expect("end");
    let mut req = get("/api/me");
    req.headers_mut().insert(
        COOKIE,
        format!("__Host-session={}", token.expose_secret())
            .parse()
            .unwrap(),
    );
    let res = oneshot(&fx.app, req).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn bumped_epoch_rejects_the_next_request_and_clears_cookies() {
    let fx = fixture(true, |b| b);
    let mut events = fx.auth.subscribe();
    let (token, session) = issue(&fx, "erin", SessionScope::Full).await;
    let cookie = format!("__Host-session={}", token.expose_secret());

    let mut req = get("/api/me");
    req.headers_mut().insert(COOKIE, cookie.parse().unwrap());
    assert_eq!(oneshot(&fx.app, req).await.status(), StatusCode::OK);

    let epoch = fx
        .auth
        .bump_authz_epoch(&session.user_id)
        .await
        .expect("bump");
    assert_eq!(epoch, 1);

    let mut req = get("/api/me");
    req.headers_mut().insert(COOKIE, cookie.parse().unwrap());
    let res = oneshot(&fx.app, req).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(json(&res)["code"], "unauthenticated");
    let cleared: Vec<_> = res
        .headers()
        .get_all(SET_COOKIE)
        .iter()
        .map(|v| v.to_str().unwrap().to_owned())
        .collect();
    assert_eq!(cleared.len(), 2, "{cleared:?}");
    assert!(
        cleared.iter().all(|c| c.contains("Max-Age=0")),
        "{cleared:?}"
    );

    let mut ended = false;
    while let Ok(event) = events.try_recv() {
        if let mbr_auth_core::SessionEvent::Ended { reason, .. } = event {
            assert_eq!(reason, mbr_auth_core::EndReason::EpochBumped);
            ended = true;
        }
    }
    assert!(ended, "an Ended(EpochBumped) event is published on resolve");
}
