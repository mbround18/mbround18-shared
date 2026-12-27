//! 047: invitations, from the link to a signed-in user, and removing a user for good.
#![cfg(feature = "passkeys")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Duration;

use axum::body::Body;
use bytes::Bytes;
use common::{Fixture, ORIGIN, identity, issue, jar_with, json, passkey_fixture};
use http::header::ORIGIN as ORIGIN_HEADER;
use http::{Request, Response, StatusCode};
use mbr_auth_axum::{AuthState, routes};
use mbr_auth_core::{
    AuthError, Invitations, MemoryAuthStore, Role, SessionScope, SessionStore as _,
    UserDirectory as _,
};
use mbr_auth_passkeys::proto::CreationChallengeResponse;
use mbr_auth_testkit::{SessionJar, SoftAuthenticator, SoftAuthenticatorOptions, capture_spans};
use mbr_testkit_http::oneshot;
use secrecy::ExposeSecret as _;
use serde_json::json;
use url::Url;

const DAY: Duration = Duration::from_hours(24);
const REDEEM: &str = "/auth/invitations/redeem";

const fn invitations(fx: &Fixture) -> &Invitations {
    fx.auth.invitations.as_ref().expect("invitations")
}

async fn invite(fx: &Fixture, sub: &str) -> String {
    let issued = invitations(fx).issue(identity(sub), DAY).await.unwrap();
    issued.token.expose_secret().to_owned()
}

async fn redeem(fx: &Fixture, jar: &mut SessionJar, token: &str) -> Response<Bytes> {
    jar.post_json(&fx.app, REDEEM, &json!({"token": token}))
        .await
}

#[tokio::test]
async fn an_invited_person_registers_a_passkey_and_gets_no_further_without_one() {
    let fx = passkey_fixture(false);
    let token = invite(&fx, "alice").await;
    let mut jar = SessionJar::new();
    let res = redeem(&fx, &mut jar, &token).await;
    assert_eq!(res.status(), StatusCode::OK, "{:?}", res.body());
    let body = json(&res);
    assert_eq!(body["provider"], "invitation");
    assert_eq!(body["scope"], "credential_management");

    let refused = jar.get(&fx.app, "/api/me").await;
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    assert_eq!(json(&refused)["code"], "insufficient_scope");

    let started = jar
        .post_json(&fx.app, "/auth/passkeys/register/start", &json!({}))
        .await;
    assert_eq!(started.status(), StatusCode::OK, "{:?}", started.body());
    let started = json(&started);
    let options: CreationChallengeResponse =
        serde_json::from_value(json!({"publicKey": started["publicKey"]})).unwrap();
    let credential = SoftAuthenticator::new(SoftAuthenticatorOptions::seeded(1))
        .register(&Url::parse(ORIGIN).unwrap(), &options);
    let finished = jar
        .post_json(
            &fx.app,
            "/auth/passkeys/register/finish",
            &json!({"challengeId": started["challengeId"], "nickname": "", "credential": credential}),
        )
        .await;
    assert_eq!(
        finished.status(),
        StatusCode::CREATED,
        "{:?}",
        finished.body()
    );
}

#[tokio::test]
async fn every_dead_token_gets_the_same_answer() {
    let fx = passkey_fixture(false);
    let used = invite(&fx, "alice").await;
    assert_eq!(
        redeem(&fx, &mut SessionJar::new(), &used).await.status(),
        StatusCode::OK
    );
    let replaced = invite(&fx, "bob").await;
    let expired = invite(&fx, "bob").await;
    let withdrawn = invite(&fx, "carol").await;
    let carol = identity("carol").user_id();
    assert!(invitations(&fx).withdraw(&carol).await.unwrap());
    fx.clock.advance(DAY);

    let mut answers = Vec::new();
    for token in [&*used, &*replaced, &*expired, &*withdrawn, "made-up", ""] {
        let mut jar = SessionJar::new();
        let res = redeem(&fx, &mut jar, token).await;
        assert_eq!(res.status(), StatusCode::GONE);
        assert!(jar.cookies().is_empty(), "{:?}", jar.cookies());
        let mut body = json(&res);
        body.as_object_mut().unwrap().remove("requestId");
        answers.push(body);
    }
    assert_eq!(answers[0]["code"], "invitation_gone");
    assert!(answers.windows(2).all(|w| w[0] == w[1]), "{answers:?}");
}

#[tokio::test]
async fn an_old_invitation_does_not_restore_a_role() {
    let fx = passkey_fixture(false);
    let mut admin = identity("alice");
    admin.roles = [Role::Admin].into();
    let issued = invitations(&fx).issue(admin.clone(), DAY).await.unwrap();
    let mut now = admin;
    now.roles.clear();
    fx.auth.users.upsert(&now).await.unwrap();

    let mut jar = SessionJar::new();
    let res = redeem(&fx, &mut jar, issued.token.expose_secret()).await;
    assert_eq!(json(&res)["identity"]["roles"], json!([]));
    assert_eq!(fx.auth.users.find(&now.user_id()).await.unwrap(), Some(now));
}

#[tokio::test]
async fn lifetimes_are_bounded() {
    let fx = passkey_fixture(false);
    let max = Invitations::MAX_LIFETIME;
    for bad in [Duration::ZERO, max + Duration::from_secs(1)] {
        let r = invitations(&fx).issue(identity("alice"), bad).await;
        assert!(matches!(r, Err(AuthError::Config(_))), "{r:?}");
    }
    assert!(invitations(&fx).issue(identity("alice"), max).await.is_ok());
}

#[tokio::test]
async fn a_cross_site_request_is_refused_and_leaves_the_invitation_open() {
    let fx = passkey_fixture(false);
    let token = invite(&fx, "alice").await;
    let req = Request::post(REDEEM)
        .header(ORIGIN_HEADER, "https://evil.example")
        .header("content-type", "application/json")
        .body(Body::from(json!({"token": token}).to_string()))
        .unwrap();
    let res = oneshot(&fx.app, req).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(json(&res)["code"], "csrf_rejected");
    let res = redeem(&fx, &mut SessionJar::new(), &token).await;
    assert_eq!(res.status(), StatusCode::OK);
}

#[tokio::test]
async fn the_token_is_never_logged() {
    let spans = capture_spans();
    let fx = passkey_fixture(false);
    let issued = invitations(&fx)
        .issue(identity("alice"), DAY)
        .await
        .unwrap();
    let token = issued.token.expose_secret();
    assert!(!format!("{issued:?}").contains(token));
    for status in [StatusCode::OK, StatusCode::GONE] {
        let res = redeem(&fx, &mut SessionJar::new(), token).await;
        assert_eq!(res.status(), status);
    }
    assert_eq!(spans.spans_named("auth.invitations.redeem").len(), 2);
    spans.assert_absent(token);
}

#[tokio::test]
async fn removing_a_user_ends_their_sessions_and_their_invitation() {
    let fx = passkey_fixture(false);
    let alice = identity("alice");
    fx.auth.users.upsert(&alice).await.unwrap();
    let (token, session) = issue(&fx, "alice", SessionScope::Full).await;
    let mut jar = jar_with(&fx, &token, &session);
    assert_eq!(jar.get(&fx.app, "/api/me").await.status(), StatusCode::OK);
    let invitation = invite(&fx, "alice").await;

    assert!(fx.auth.remove_user(&alice.user_id()).await.unwrap());
    let res = jar.get(&fx.app, "/api/me").await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let res = redeem(&fx, &mut SessionJar::new(), &invitation).await;
    assert_eq!(res.status(), StatusCode::GONE);
    assert!(!fx.auth.remove_user(&alice.user_id()).await.unwrap());
}

#[tokio::test]
async fn invitations_are_off_unless_asked_for_and_need_passkeys() {
    let origin = Url::parse(ORIGIN).unwrap();
    let r = AuthState::builder(origin.clone())
        .store(MemoryAuthStore::new())
        .invitations(MemoryAuthStore::new())
        .finish();
    assert!(matches!(r, Err(AuthError::Config(_))), "{r:?}");

    let passkeys = mbr_auth_passkeys::PasskeyConfig::builder(origin.clone())
        .finish()
        .unwrap();
    let auth = AuthState::builder(origin)
        .store_with_passkeys(MemoryAuthStore::new())
        .passkeys(passkeys)
        .finish()
        .unwrap();
    let app = axum::Router::new()
        .nest("/auth", routes(auth.clone()))
        .with_state(auth);
    let res = SessionJar::new()
        .post_json(&app, REDEEM, &json!({"token": "x"}))
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

/// The directory losing a user between the redemption and the new session looks the same as
/// invitations kept in a store the directory can't see.
#[tokio::test]
async fn no_session_survives_for_a_user_who_is_gone() {
    let origin = Url::parse(ORIGIN).unwrap();
    let passkeys = mbr_auth_passkeys::PasskeyConfig::builder(origin.clone())
        .finish()
        .unwrap();
    let store = MemoryAuthStore::new();
    let auth = AuthState::builder(origin)
        .store_with_passkeys(store.clone())
        .invitations(MemoryAuthStore::new())
        .passkeys(passkeys)
        .finish()
        .unwrap();
    let app = axum::Router::new()
        .nest("/auth", routes(auth.clone()))
        .with_state(auth.clone());
    let alice = identity("alice");
    let issued = auth
        .invitations
        .as_ref()
        .unwrap()
        .issue(alice.clone(), DAY)
        .await
        .unwrap();
    let mut jar = SessionJar::new();
    let res = jar
        .post_json(
            &app,
            REDEEM,
            &json!({"token": issued.token.expose_secret()}),
        )
        .await;
    assert_eq!(json(&res)["code"], "unknown_user");
    assert!(jar.cookies().is_empty());
    let left = store.sessions_for_user(&alice.user_id()).await.unwrap();
    assert!(left.is_empty(), "{left:?}");
}

#[tokio::test]
async fn removing_a_user_clears_a_separate_passkey_store() {
    let origin = Url::parse(ORIGIN).unwrap();
    let passkeys = mbr_auth_passkeys::PasskeyConfig::builder(origin.clone())
        .finish()
        .unwrap();
    let auth = AuthState::builder(origin.clone())
        .store(MemoryAuthStore::new())
        .passkey_store(mbr_auth_passkeys::SharedCredentialStore::new(
            MemoryAuthStore::new(),
        ))
        .passkeys(passkeys)
        .finish()
        .unwrap();
    let alice = identity("alice");
    let user = alice.user_id();
    auth.users.upsert(&alice).await.unwrap();
    let ceremonies = auth.passkeys.as_ref().unwrap();
    let start = ceremonies.register_start(&alice).await.unwrap();
    let credential = SoftAuthenticator::new(SoftAuthenticatorOptions::seeded(1))
        .register(&origin, &start.public_key);
    ceremonies
        .register_finish(&user, &start.challenge_id, "", &credential)
        .await
        .unwrap();
    assert_eq!(ceremonies.list(&user).await.unwrap().passkeys.len(), 1);

    assert!(auth.remove_user(&user).await.unwrap());
    let left = ceremonies.list(&user).await.unwrap();
    assert_eq!(left.passkeys.len(), 0);
    assert_eq!(left.recovery_codes_remaining, 0);
}
