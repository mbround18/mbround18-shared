//! T048/T051: passkey registration, passkey-only sign-in, clone detection, recovery codes, the
//! last-credential rule and passkey-only deployments.
#![cfg(feature = "passkeys")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::body::Body;
use bytes::Bytes;
use common::{Fixture, ORIGIN, get, issue, jar_with, json, login, passkey_fixture};
use http::header::{COOKIE, ORIGIN as ORIGIN_HEADER, SET_COOKIE};
use http::{Request, Response, StatusCode};
use mbr_auth_core::{SessionScope, UserDirectory as _};
use mbr_auth_passkeys::proto::{CreationChallengeResponse, RequestChallengeResponse};
use mbr_auth_testkit::{SessionJar, SoftAuthenticator, SoftAuthenticatorOptions};
use mbr_testkit_http::oneshot;
use serde_json::{Value, json};
use url::Url;

fn origin() -> Url {
    Url::parse(ORIGIN).unwrap()
}

fn authenticator(seed: u64) -> SoftAuthenticator {
    SoftAuthenticator::new(SoftAuthenticatorOptions::seeded(seed))
}

fn set_cookies(res: &Response<Bytes>) -> Vec<String> {
    res.headers()
        .get_all(SET_COOKIE)
        .iter()
        .map(|v| v.to_str().unwrap().to_owned())
        .collect()
}

async fn register(
    fx: &Fixture,
    jar: &mut SessionJar,
    authn: &mut SoftAuthenticator,
    nickname: &str,
) -> Value {
    let started = jar
        .post_json(&fx.app, "/auth/passkeys/register/start", &json!({}))
        .await;
    assert_eq!(started.status(), StatusCode::OK, "{:?}", started.body());
    let body = json(&started);
    let options: CreationChallengeResponse =
        serde_json::from_value(json!({"publicKey": body["publicKey"]})).expect("options");
    let credential = authn.register(&origin(), &options);
    let finished = jar
        .post_json(
            &fx.app,
            "/auth/passkeys/register/finish",
            &json!({
                "challengeId": body["challengeId"],
                "nickname": nickname,
                "credential": credential,
            }),
        )
        .await;
    assert_eq!(
        finished.status(),
        StatusCode::CREATED,
        "{:?}",
        finished.body()
    );
    json(&finished)
}

async fn passkey_login(
    fx: &Fixture,
    jar: &mut SessionJar,
    authn: &mut SoftAuthenticator,
) -> Response<Bytes> {
    let started = jar
        .post_json(&fx.app, "/auth/passkeys/login/start", &json!({}))
        .await;
    assert_eq!(started.status(), StatusCode::OK, "{:?}", started.body());
    let body = json(&started);
    assert!(
        body["publicKey"]["allowCredentials"].is_null()
            || body["publicKey"]["allowCredentials"]
                .as_array()
                .is_some_and(Vec::is_empty),
        "discoverable request: {body}"
    );
    assert_eq!(body["publicKey"]["userVerification"], "required");
    let options: RequestChallengeResponse =
        serde_json::from_value(json!({"publicKey": body["publicKey"]})).expect("options");
    let credential = authn.authenticate(&origin(), &options);
    jar.post_json(
        &fx.app,
        "/auth/passkeys/login/finish",
        &json!({"challengeId": body["challengeId"], "credential": credential}),
    )
    .await
}

async fn logout(fx: &Fixture, jar: &mut SessionJar) {
    let res = jar.post_json(&fx.app, "/auth/logout", &json!({})).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER, "{:?}", res.body());
    assert!(
        jar.cookie("__Host-session").is_none(),
        "{:?}",
        jar.cookies()
    );
}

#[tokio::test]
async fn register_then_sign_in_with_the_passkey_alone() {
    let fx = passkey_fixture(true);
    let mut jar = login(&fx, "alice", "code-1").await;
    let me = json(&jar.get(&fx.app, "/auth/me").await);
    let user_id = me["userId"].as_str().unwrap().to_owned();

    let mut authn = authenticator(1);
    let registered = register(&fx, &mut jar, &mut authn, "YubiKey 5C").await;
    assert_eq!(registered["credential"]["nickname"], "YubiKey 5C");
    assert_eq!(registered["credential"]["cloned"], false);
    assert_eq!(registered["credential"]["counterSupported"], true);
    assert_eq!(registered["credential"]["transports"], json!(["internal"]));
    let codes = registered["recoveryCodes"].as_array().expect("codes");
    assert_eq!(codes.len(), 10);

    let mut second = authenticator(2);
    let again = register(&fx, &mut jar, &mut second, "").await;
    assert!(
        again["recoveryCodes"].is_null(),
        "only the first passkey mints codes"
    );
    assert_eq!(again["credential"]["nickname"], "Passkey");

    let listing = json(&jar.get(&fx.app, "/auth/passkeys").await);
    assert_eq!(listing["passkeys"].as_array().unwrap().len(), 2);
    assert_eq!(listing["recoveryCodesRemaining"], 10);

    logout(&fx, &mut jar).await;
    assert_eq!(
        jar.get(&fx.app, "/auth/me").await.status(),
        StatusCode::UNAUTHORIZED
    );

    let res = passkey_login(&fx, &mut jar, &mut authn).await;
    assert_eq!(res.status(), StatusCode::OK, "{:?}", res.body());
    let body = json(&res);
    assert_eq!(body["provider"], "passkey");
    assert_eq!(body["scope"], "full");
    assert_eq!(body["userId"], user_id);
    assert_eq!(set_cookies(&res).len(), 2);

    let me = jar.get(&fx.app, "/api/me").await;
    assert_eq!(me.status(), StatusCode::OK);
    assert_eq!(json(&me)["user"], user_id);

    let listing = json(&jar.get(&fx.app, "/auth/passkeys").await);
    let used = listing["passkeys"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["nickname"] == "YubiKey 5C")
        .unwrap();
    assert!(used["lastUsedAt"].is_string(), "{used}");
}

#[tokio::test]
async fn counter_rollback_flags_the_credential() {
    let fx = passkey_fixture(true);
    let mut jar = login(&fx, "bob", "code-2").await;
    let mut authn = authenticator(3);
    register(&fx, &mut jar, &mut authn, "key").await;
    logout(&fx, &mut jar).await;

    assert_eq!(
        passkey_login(&fx, &mut jar, &mut authn).await.status(),
        StatusCode::OK
    );
    logout(&fx, &mut jar).await;

    let mut cloned = authn.clone_authenticator();
    cloned.set_counter(0);
    let res = passkey_login(&fx, &mut jar, &mut cloned).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(json(&res)["code"], "credential_cloned");
    assert!(jar.cookie("__Host-session").is_none());

    let res = passkey_login(&fx, &mut jar, &mut authn).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "flagged credential");
    assert_eq!(json(&res)["code"], "invalid_credential");
}

#[tokio::test]
async fn recovery_code_opens_a_short_management_session() {
    let fx = passkey_fixture(true);
    let mut jar = login(&fx, "carol", "code-3").await;
    let mut authn = authenticator(4);
    let registered = register(&fx, &mut jar, &mut authn, "key").await;
    let codes: Vec<String> = serde_json::from_value(registered["recoveryCodes"].clone()).unwrap();
    logout(&fx, &mut jar).await;

    let res = jar
        .post_json(&fx.app, "/auth/recovery", &json!({"code": codes[0]}))
        .await;
    assert_eq!(res.status(), StatusCode::OK, "{:?}", res.body());
    let body = json(&res);
    assert_eq!(body["provider"], "recovery");
    assert_eq!(body["scope"], "credential_management");
    let cookies = set_cookies(&res);
    assert_eq!(cookies.len(), 2, "{cookies:?}");
    assert!(
        cookies.iter().all(|c| c.contains("Max-Age=900")),
        "{cookies:?}"
    );

    let me = jar.get(&fx.app, "/api/me").await;
    assert_eq!(me.status(), StatusCode::FORBIDDEN);
    assert_eq!(json(&me)["code"], "insufficient_scope");

    let listing = json(&jar.get(&fx.app, "/auth/passkeys").await);
    assert_eq!(listing["recoveryCodesRemaining"], 9);

    let reuse = SessionJar::new()
        .post_json(&fx.app, "/auth/recovery", &json!({"code": codes[0]}))
        .await;
    assert_eq!(reuse.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(json(&reuse)["code"], "invalid_recovery_code");

    let garbage = SessionJar::new()
        .post_json(&fx.app, "/auth/recovery", &json!({"code": "nope"}))
        .await;
    assert_eq!(garbage.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(json(&garbage)["code"], "invalid_recovery_code");

    let regenerated = jar
        .post_json(&fx.app, "/auth/recovery/regenerate", &json!({}))
        .await;
    assert_eq!(regenerated.status(), StatusCode::OK);
    let fresh = json(&regenerated)["recoveryCodes"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(fresh, 10);
    let stale = SessionJar::new()
        .post_json(&fx.app, "/auth/recovery", &json!({"code": codes[1]}))
        .await;
    assert_eq!(
        stale.status(),
        StatusCode::UNAUTHORIZED,
        "old set invalidated"
    );

    let mut second = authenticator(5);
    let added = register(&fx, &mut jar, &mut second, "replacement").await;
    assert!(added["recoveryCodes"].is_null());
}

#[tokio::test]
async fn rename_and_delete_with_the_last_credential_rule() {
    let fx = passkey_fixture(true);
    let mut jar = login(&fx, "dave", "code-4").await;
    let mut authn = authenticator(6);
    let registered = register(&fx, &mut jar, &mut authn, "old name").await;
    let id = registered["credential"]["credentialId"]
        .as_str()
        .unwrap()
        .to_owned();

    let mut req = Request::patch(format!("/auth/passkeys/{id}"))
        .header(http::header::CONTENT_TYPE, "application/json")
        .header(mbr_auth_axum::CSRF_HEADER, jar.csrf().unwrap())
        .body(Body::from(r#"{"nickname":"new name"}"#))
        .unwrap();
    req.headers_mut()
        .insert(COOKIE, jar.cookie_header().unwrap());
    let res = oneshot(&fx.app, req).await;
    assert_eq!(res.status(), StatusCode::OK, "{:?}", res.body());
    assert_eq!(json(&res)["nickname"], "new name");

    let mut req = Request::delete("/auth/passkeys/AAAA")
        .header(mbr_auth_axum::CSRF_HEADER, jar.csrf().unwrap())
        .body(Body::empty())
        .unwrap();
    req.headers_mut()
        .insert(COOKIE, jar.cookie_header().unwrap());
    let res = oneshot(&fx.app, req).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert_eq!(json(&res)["code"], "not_found");

    // With an OIDC provider configured the last passkey may go.
    let mut req = Request::delete(format!("/auth/passkeys/{id}"))
        .header(mbr_auth_axum::CSRF_HEADER, jar.csrf().unwrap())
        .body(Body::empty())
        .unwrap();
    req.headers_mut()
        .insert(COOKIE, jar.cookie_header().unwrap());
    let res = oneshot(&fx.app, req).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT, "{:?}", res.body());
    let listing = json(&jar.get(&fx.app, "/auth/passkeys").await);
    assert_eq!(listing["passkeys"], json!([]));
}

#[tokio::test]
async fn passkey_only_deployment() {
    let fx = passkey_fixture(false);

    let res = oneshot(&fx.app, get("/auth/login")).await;
    assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(json(&res)["code"], "provider_unavailable");

    let res = oneshot(&fx.app, get("/api/me")).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(json(&res)["loginUrl"], "/auth/passkeys/login/start");

    // Seed a user the way an invite flow would, then register from a directly issued session.
    let (token, session) = issue(&fx, "erin", SessionScope::Full).await;
    fx.auth.users.upsert(&session.identity).await.unwrap();
    let mut jar = jar_with(&fx, &token, &session);
    let mut authn = authenticator(7);
    let registered = register(&fx, &mut jar, &mut authn, "only key").await;
    let id = registered["credential"]["credentialId"]
        .as_str()
        .unwrap()
        .to_owned();

    let mut req = Request::delete(format!("/auth/passkeys/{id}"))
        .header(mbr_auth_axum::CSRF_HEADER, jar.csrf().unwrap())
        .body(Body::empty())
        .unwrap();
    req.headers_mut()
        .insert(COOKIE, jar.cookie_header().unwrap());
    let res = oneshot(&fx.app, req).await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(json(&res)["code"], "last_credential");

    logout(&fx, &mut jar).await;
    let res = passkey_login(&fx, &mut jar, &mut authn).await;
    assert_eq!(res.status(), StatusCode::OK, "{:?}", res.body());
    assert_eq!(json(&res)["userId"], session.user_id.as_str());
}

#[tokio::test]
async fn csrf_layer_exempts_anonymous_sign_in_but_not_cross_site() {
    let fx = passkey_fixture(true);

    let res = oneshot(&fx.app, common::post("/auth/passkeys/login/start")).await;
    assert_eq!(res.status(), StatusCode::OK, "no session needed");

    let req = Request::post("/auth/passkeys/login/start")
        .header(ORIGIN_HEADER, "https://evil.example")
        .body(Body::empty())
        .unwrap();
    let res = oneshot(&fx.app, req).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(json(&res)["code"], "csrf_rejected");

    let req = Request::post("/auth/recovery")
        .header("sec-fetch-site", "cross-site")
        .header(http::header::CONTENT_TYPE, "application/json")
        .body(Body::from(r#"{"code":"x"}"#))
        .unwrap();
    let res = oneshot(&fx.app, req).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(json(&res)["code"], "csrf_rejected");

    let res = oneshot(&fx.app, common::post("/auth/passkeys/register/start")).await;
    assert_eq!(
        res.status(),
        StatusCode::UNAUTHORIZED,
        "registration needs a session"
    );

    let jar = login(&fx, "frank", "code-5").await;
    let mut req = common::post("/auth/passkeys/register/start");
    req.headers_mut()
        .insert(COOKIE, jar.cookie_header().unwrap());
    let res = oneshot(&fx.app, req).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN, "no token, no origin");
    assert_eq!(json(&res)["code"], "csrf_rejected");

    let bad = SessionJar::new()
        .post_json(
            &fx.app,
            "/auth/passkeys/login/finish",
            &json!({"challengeId": "nope", "credential": {}}),
        )
        .await;
    assert_eq!(bad.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json(&bad)["code"], "invalid_json");
}
