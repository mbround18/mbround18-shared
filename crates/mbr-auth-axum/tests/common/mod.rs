//! Shared fixtures: an `AuthState` over the in-memory store and the in-process `FakeProvider`.
#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::missing_panics_doc
)]

use std::collections::BTreeSet;
use std::sync::Arc;

use axum::body::Body;
use axum::{Extension, Json, Router};
use bytes::Bytes;
use http::header::{CONTENT_TYPE, LOCATION};
use http::{Request, Response, StatusCode};
use mbr_auth_axum::{AuthState, CsrfLayer, ManagementUser, OptionalUser, SessionUser, routes};
use mbr_auth_core::{Identity, MemoryAuthStore, Session, SessionScope};
use mbr_auth_testkit::{ClaimsBuilder, FakeClock, FakeProvider, SessionJar};
use secrecy::SecretString;
use url::Url;

pub(crate) const ORIGIN: &str = "https://app.example";
pub(crate) const ISSUER: &str = "https://idp.example/realms/test";

pub(crate) struct Fixture {
    pub(crate) auth: AuthState,
    pub(crate) fake: FakeProvider,
    pub(crate) clock: Arc<FakeClock>,
    pub(crate) app: Router,
}

/// Build the fixture; `customise` tweaks the builder (end-session, require token, …).
pub(crate) fn fixture(
    end_session: bool,
    customise: impl FnOnce(mbr_auth_axum::AuthStateBuilder) -> mbr_auth_axum::AuthStateBuilder,
) -> Fixture {
    let clock = Arc::new(FakeClock::new(std::time::SystemTime::now()));
    let fake =
        FakeProvider::new(Url::parse(ISSUER).unwrap(), clock.clone()).with_end_session(end_session);
    let builder = AuthState::builder(Url::parse(ORIGIN).unwrap())
        .provider(fake.clone())
        .store(MemoryAuthStore::new());
    let auth = customise(builder).finish().expect("auth state");
    let app = Router::new()
        .route(
            "/api/me",
            axum::routing::get(|SessionUser(s): SessionUser| async move {
                Json(serde_json::json!({"user": s.user_id.as_str()}))
            }),
        )
        .route(
            "/api/manage",
            axum::routing::get(|ManagementUser(s): ManagementUser| async move {
                s.user_id.as_str().to_owned()
            }),
        )
        .route(
            "/api/optional",
            axum::routing::get(|OptionalUser(s): OptionalUser| async move {
                s.map_or_else(|| "anonymous".to_owned(), |s| s.user_id.as_str().to_owned())
            }),
        )
        .route(
            "/api/mutate",
            axum::routing::post(|Extension(s): Extension<Arc<Session>>| async move {
                s.user_id.as_str().to_owned()
            }),
        )
        .layer(CsrfLayer::new(auth.clone()))
        .nest("/auth", routes(auth.clone()))
        .with_state(auth.clone());
    Fixture {
        auth,
        fake,
        clock,
        app,
    }
}

/// A fixture with passkeys enabled; the CSRF layer wraps the `/auth` routes too, so the
/// anonymous sign-in exemption is exercised. `with_provider = false` is a passkey-only
/// deployment.
#[cfg(feature = "passkeys")]
pub(crate) fn passkey_fixture(with_provider: bool) -> Fixture {
    let origin = Url::parse(ORIGIN).unwrap();
    let clock = Arc::new(FakeClock::new(std::time::SystemTime::now()));
    let fake =
        FakeProvider::new(Url::parse(ISSUER).unwrap(), clock.clone()).with_end_session(false);
    let passkeys = mbr_auth_passkeys::PasskeyConfig::builder(origin.clone())
        .finish()
        .expect("passkey config");
    let store = MemoryAuthStore::new();
    let mut builder = AuthState::builder(origin)
        .store_with_passkeys(store.clone())
        .invitations(store)
        .clock(clock.clone())
        .passkeys(passkeys);
    if with_provider {
        builder = builder.provider(fake.clone());
    }
    let auth = builder.finish().expect("auth state");
    let app = Router::new()
        .route(
            "/api/me",
            axum::routing::get(|SessionUser(s): SessionUser| async move {
                Json(serde_json::json!({"user": s.user_id.as_str()}))
            }),
        )
        .nest("/auth", routes(auth.clone()))
        .layer(CsrfLayer::new(auth.clone()))
        .with_state(auth.clone());
    Fixture {
        auth,
        fake,
        clock,
        app,
    }
}

/// Put a directly issued session into a jar, as if the browser had just logged in.
pub(crate) fn jar_with(fx: &Fixture, token: &SecretString, session: &Session) -> SessionJar {
    let max_age = fx.auth.policy().absolute;
    let mut headers = http::HeaderMap::new();
    headers.append(
        http::header::SET_COOKIE,
        fx.auth.cookies.set_session(token, max_age),
    );
    headers.append(
        http::header::SET_COOKIE,
        fx.auth.cookies.set_csrf(&session.csrf_token(), max_age),
    );
    let mut jar = SessionJar::new();
    jar.absorb(&headers);
    jar
}

pub(crate) fn claims(sub: &str) -> mbr_auth_core::Claims {
    ClaimsBuilder::new(sub)
        .email(&format!("{sub}@example.com"))
        .name("Test User")
        .build()
}

pub(crate) fn identity(sub: &str) -> Identity {
    Identity {
        subject: sub.to_owned(),
        issuer: ISSUER.to_owned(),
        email: Some(format!("{sub}@example.com")),
        display_name: None,
        roles: BTreeSet::new(),
        claims: serde_json::Map::new(),
        memberships: mbr_auth_core::Memberships::default(),
    }
}

/// Issue a session directly and return the raw token.
pub(crate) async fn issue(fx: &Fixture, sub: &str, scope: SessionScope) -> (SecretString, Session) {
    fx.auth
        .sessions
        .issue_identity(identity(sub), None, "fake", scope)
        .await
        .expect("issue")
}

pub(crate) fn location(res: &Response<Bytes>) -> String {
    res.headers()
        .get(LOCATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_else(|| panic!("no Location on {}", res.status()))
        .to_owned()
}

pub(crate) fn json(res: &Response<Bytes>) -> serde_json::Value {
    assert!(
        res.headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|c| c.starts_with("application/json")),
        "not json: {:?}",
        res.headers()
    );
    serde_json::from_slice(res.body()).expect("json body")
}

pub(crate) fn get(path: &str) -> Request<Body> {
    Request::get(path).body(Body::empty()).unwrap()
}

pub(crate) fn post(path: &str) -> Request<Body> {
    Request::post(path).body(Body::empty()).unwrap()
}

/// Run the full fake login and return a jar holding the session and CSRF cookies.
pub(crate) async fn login(fx: &Fixture, sub: &str, code: &str) -> SessionJar {
    let mut jar = SessionJar::new();
    let started = jar.get(&fx.app, "/auth/login?return_to=/after").await;
    assert_eq!(started.status(), StatusCode::SEE_OTHER);
    let authorize = Url::parse(&location(&started)).unwrap();
    let state = authorize
        .query_pairs()
        .find(|(k, _)| k == "state")
        .map(|(_, v)| v.into_owned())
        .expect("state");
    fx.fake.stage_code(code, claims(sub));
    let back = jar
        .get(
            &fx.app,
            &format!("/auth/callback?code={code}&state={state}"),
        )
        .await;
    assert_eq!(back.status(), StatusCode::SEE_OTHER, "{:?}", back.body());
    assert_eq!(location(&back), "/after");
    jar
}
