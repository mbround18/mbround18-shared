//! 016 T039: per-route passkey approval (contracts/http-approval.md).
#![cfg(all(feature = "passkeys", feature = "macros"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::Request as AxumRequest;
use axum::middleware::{self, Next};
use axum::routing::post;
use axum::{Router, response::Response};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use http::header::{CONTENT_TYPE, COOKIE, LOCATION};
use http::{Request, StatusCode};
use mbr_auth_axum::approval::{APPROVAL_HEADER, ApprovalLayer, ApprovalSpec};
use mbr_auth_axum::{
    ApiKeyId, AuthState, AuthedUser, Principal, require_approval, require_role, routes,
};
use mbr_auth_core::{ClaimsConfig, Memberships, MemoryAuthStore, Requirement, ScopedRole};
use mbr_auth_passkeys::PasskeyConfig;
use mbr_auth_passkeys::proto::{CreationChallengeResponse, RequestChallengeResponse};
use mbr_auth_testkit::{
    ClaimsBuilder, Clock, FakeClock, FakeProvider, SessionJar, SoftAuthenticator,
    SoftAuthenticatorOptions,
};
use serde_json::{Value, json};
use url::Url;

const ORIGIN: &str = "https://app.example";

struct Fx {
    app: Router,
    kc: FakeProvider,
    clock: Arc<FakeClock>,
}

async fn echo(body: Bytes) -> Bytes {
    body
}

// The macro form, with the guard outside the approval (its `Guard` parameter is lifted)...
#[require_role("deployer")]
#[require_approval]
async fn deploy(body: Bytes) -> Bytes {
    body
}

// ...and inside it (the attribute is absorbed). Either way the role check runs first.
#[require_approval(window = "60s")]
#[require_role("deployer")]
async fn windowed(body: Bytes) -> Bytes {
    body
}

/// Stands in for an API-key layer: marks the caller as a non-browser principal.
async fn api_key(mut req: AxumRequest, next: Next) -> Response {
    let exempt = req.headers().contains_key("x-exempt");
    let mut memberships = Memberships::default();
    if exempt {
        memberships.roles.insert(ScopedRole::provider("automation"));
    }
    req.extensions_mut().insert(AuthedUser {
        via: Principal::ApiKey(ApiKeyId("ci".to_owned())),
        memberships: Arc::new(memberships),
    });
    next.run(req).await
}

fn fixture() -> Fx {
    let origin = Url::parse(ORIGIN).unwrap();
    let clock = Arc::new(FakeClock::new(std::time::SystemTime::now()));
    let kc = FakeProvider::new(
        Url::parse("https://idp.test/realms/keel").unwrap(),
        clock.clone() as Arc<dyn Clock>,
    )
    .with_claims_config(ClaimsConfig::keycloak())
    .with_end_session(false);
    let auth = AuthState::builder(origin.clone())
        .store_with_passkeys(MemoryAuthStore::new())
        .passkeys(PasskeyConfig::builder(origin).finish().unwrap())
        .provider(kc.clone())
        .clock(clock.clone() as Arc<dyn Clock>)
        .finish()
        .expect("auth state");
    let layer = |spec: ApprovalSpec, label: &str| {
        ApprovalLayer::new(auth.clone(), spec)
            .unwrap()
            .requiring(Requirement::role("deployer"))
            .named(label)
    };
    let api = Router::new()
        .route("/api/deploy", post(echo))
        .route_layer(
            ApprovalLayer::new(
                auth.clone(),
                ApprovalSpec::per_request().exempt_bearer(ScopedRole::provider("automation")),
            )
            .unwrap()
            .named("/api/deploy"),
        )
        .layer(middleware::from_fn(api_key));
    let app = Router::new()
        .route("/deploy/{id}", post(deploy))
        .route("/window", post(windowed))
        .route(
            "/small",
            post(echo).route_layer(layer(
                ApprovalSpec::per_request().with_body_limit(8),
                "/small",
            )),
        )
        .merge(api)
        .nest("/auth", routes(auth.clone()))
        .with_state(auth);
    Fx { app, kc, clock }
}

fn json_of(res: &http::Response<Bytes>) -> Value {
    serde_json::from_slice(res.body()).unwrap_or_else(|_| panic!("json: {:?}", res.body()))
}

fn code(res: &http::Response<Bytes>) -> String {
    json_of(res)["code"].as_str().unwrap_or_default().to_owned()
}

async fn login(fx: &Fx, roles: &[&str], code: &str) -> SessionJar {
    let mut jar = SessionJar::new();
    let started = jar.get(&fx.app, "/auth/login").await;
    let authorize = Url::parse(started.headers()[LOCATION].to_str().unwrap()).unwrap();
    let state = authorize
        .query_pairs()
        .find(|(k, _)| k == "state")
        .unwrap()
        .1
        .into_owned();
    fx.kc.stage_code(
        code,
        ClaimsBuilder::new("alice")
            .keycloak(roles, &[("keel", &["deploy"])], &[])
            .build(),
    );
    let back = jar
        .get(
            &fx.app,
            &format!("/auth/callback?code={code}&state={state}"),
        )
        .await;
    assert_eq!(back.status(), StatusCode::SEE_OTHER, "{:?}", back.body());
    jar
}

async fn register(fx: &Fx, jar: &mut SessionJar, authn: &mut SoftAuthenticator) {
    let started = jar
        .post_json(&fx.app, "/auth/passkeys/register/start", &json!({}))
        .await;
    assert_eq!(started.status(), StatusCode::OK, "{:?}", started.body());
    let body = json_of(&started);
    let options: CreationChallengeResponse =
        serde_json::from_value(json!({"publicKey": body["publicKey"]})).unwrap();
    let credential = authn.register(&Url::parse(ORIGIN).unwrap(), &options);
    let finished = jar
        .post_json(
            &fx.app,
            "/auth/passkeys/register/finish",
            &json!({"challengeId": body["challengeId"], "nickname": "key", "credential": credential}),
        )
        .await;
    assert_eq!(finished.status(), StatusCode::CREATED);
}

/// A signed-in deployer with one passkey.
async fn deployer(fx: &Fx) -> (SessionJar, SoftAuthenticator) {
    let mut jar = login(fx, &["deployer"], "c1").await;
    let mut authn = SoftAuthenticator::new(SoftAuthenticatorOptions::seeded(7));
    register(fx, &mut jar, &mut authn).await;
    (jar, authn)
}

fn request(uri: &str, body: &str, approval: Option<&str>) -> Request<Body> {
    let mut b = Request::builder()
        .method("POST")
        .uri(uri)
        .header(CONTENT_TYPE, "application/json");
    if let Some(h) = approval {
        b = b.header(APPROVAL_HEADER, h);
    }
    b.body(Body::from(body.to_owned())).unwrap()
}

/// Answer a 403 `approval_required` with the authenticator; returns the retry header.
fn approve(authn: &mut SoftAuthenticator, challenge: &http::Response<Bytes>) -> String {
    assert_eq!(challenge.status(), StatusCode::FORBIDDEN);
    let body = json_of(challenge);
    assert_eq!(body["code"], "approval_required", "{body}");
    let approval = &body["approval"];
    let options: RequestChallengeResponse =
        serde_json::from_value(json!({"publicKey": approval["publicKey"]})).unwrap();
    let credential = authn.authenticate(&Url::parse(ORIGIN).unwrap(), &options);
    let retry = json!({"challengeId": approval["challengeId"], "credential": credential});
    URL_SAFE_NO_PAD.encode(serde_json::to_vec(&retry).unwrap())
}

#[tokio::test]
async fn first_request_is_challenged_and_the_approved_retry_runs() {
    let fx = fixture();
    let (mut jar, mut authn) = deployer(&fx).await;
    let first = jar
        .send(&fx.app, request("/deploy/7?force=1", r#"{"v":1}"#, None))
        .await;
    let body = json_of(&first);
    assert_eq!(body["error"], "This action needs passkey approval.");
    assert_eq!(body["approval"]["mode"], "request");
    assert!(body["approval"]["expiresAt"].is_string());
    let header = approve(&mut authn, &first);
    let ok = jar
        .send(
            &fx.app,
            request("/deploy/7?force=1", r#"{"v":1}"#, Some(&header)),
        )
        .await;
    assert_eq!(ok.status(), StatusCode::OK, "{:?}", ok.body());
    assert_eq!(
        ok.body().as_ref(),
        br#"{"v":1}"#,
        "the handler sees the body"
    );

    // Single use: the same approval cannot run the action twice.
    let replay = jar
        .send(
            &fx.app,
            request("/deploy/7?force=1", r#"{"v":1}"#, Some(&header)),
        )
        .await;
    assert_eq!(replay.status(), StatusCode::FORBIDDEN);
    assert_eq!(code(&replay), "approval_invalid");
    assert!(json_of(&replay).get("approval").is_none());
}

#[tokio::test]
async fn an_approval_does_not_cover_a_different_request() {
    let fx = fixture();
    let (mut jar, mut authn) = deployer(&fx).await;
    for (uri, body) in [
        ("/deploy/7", r#"{"v":2}"#),
        ("/deploy/8", r#"{"v":1}"#),
        ("/deploy/7?force=1", r#"{"v":1}"#),
    ] {
        let first = jar
            .send(&fx.app, request("/deploy/7", r#"{"v":1}"#, None))
            .await;
        let header = approve(&mut authn, &first);
        let res = jar.send(&fx.app, request(uri, body, Some(&header))).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "{uri} {body}");
        assert_eq!(code(&res), "approval_invalid");
    }
}

#[tokio::test]
async fn malformed_header_is_invalid() {
    let fx = fixture();
    let (mut jar, _authn) = deployer(&fx).await;
    let res = jar
        .send(&fx.app, request("/deploy/1", "{}", Some("not-base64!")))
        .await;
    assert_eq!(code(&res), "approval_invalid");
}

#[tokio::test]
async fn role_check_runs_first_and_issues_no_challenge() {
    let fx = fixture();
    let mut jar = login(&fx, &["viewer"], "c2").await;
    let res = jar.send(&fx.app, request("/deploy/1", "{}", None)).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_ne!(code(&res), "approval_required");
    assert!(json_of(&res).get("approval").is_none());

    let anon = SessionJar::new()
        .send(&fx.app, request("/deploy/1", "{}", None))
        .await;
    assert_eq!(anon.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn oversized_body_is_rejected_before_approval() {
    let fx = fixture();
    let (mut jar, _authn) = deployer(&fx).await;
    let res = jar
        .send(&fx.app, request("/small", r#"{"much":"too long"}"#, None))
        .await;
    assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(code(&res), "payload_too_large");
}

#[tokio::test]
async fn user_without_a_passkey_is_told_where_to_register() {
    let fx = fixture();
    let mut jar = login(&fx, &["deployer"], "c3").await;
    let res = jar.send(&fx.app, request("/deploy/1", "{}", None)).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    let body = json_of(&res);
    assert_eq!(body["code"], "passkey_required");
    assert_eq!(body["registerUrl"], "/auth/passkeys/register/start");
}

#[tokio::test]
async fn non_browser_callers_are_refused_unless_exempt() {
    let fx = fixture();
    let res = SessionJar::new()
        .send(&fx.app, request("/api/deploy", "{}", None))
        .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(code(&res), "approval_not_available");

    let mut req = request("/api/deploy", "{}", None);
    req.headers_mut()
        .insert("x-exempt", http::HeaderValue::from_static("1"));
    let res = SessionJar::new().send(&fx.app, req).await;
    assert_eq!(res.status(), StatusCode::OK);
}

#[tokio::test]
async fn window_mode_admits_the_route_until_it_expires() {
    let fx = fixture();
    let (mut jar, mut authn) = deployer(&fx).await;
    let first = jar.send(&fx.app, request("/window", "{}", None)).await;
    assert_eq!(json_of(&first)["approval"]["mode"], "window");
    let header = approve(&mut authn, &first);
    let ok = jar
        .send(&fx.app, request("/window", "{}", Some(&header)))
        .await;
    assert_eq!(ok.status(), StatusCode::OK, "{:?}", ok.body());

    // Inside the window: a different body, no header, still admitted.
    let again = jar
        .send(&fx.app, request("/window", r#"{"n":2}"#, None))
        .await;
    assert_eq!(again.status(), StatusCode::OK);

    // The window does not cover other routes.
    let other = jar.send(&fx.app, request("/deploy/1", "{}", None)).await;
    assert_eq!(code(&other), "approval_required");

    // Nor another session of the same user.
    let mut other_session = login(&fx, &["deployer"], "c4").await;
    let res = other_session
        .send(&fx.app, request("/window", "{}", None))
        .await;
    assert_eq!(code(&res), "approval_required");

    fx.clock.advance(Duration::from_secs(61));
    let expired = jar.send(&fx.app, request("/window", "{}", None)).await;
    assert_eq!(code(&expired), "approval_required");
}

#[tokio::test]
async fn concurrent_replays_succeed_exactly_once() {
    let fx = fixture();
    let (mut jar, mut authn) = deployer(&fx).await;
    let first = jar.send(&fx.app, request("/deploy/9", "{}", None)).await;
    let header = approve(&mut authn, &first);
    let cookie = jar.cookie_header().unwrap();
    let mut set = tokio::task::JoinSet::new();
    for _ in 0..10 {
        let app = fx.app.clone();
        let mut req = request("/deploy/9", "{}", Some(&header));
        req.headers_mut().insert(COOKIE, cookie.clone());
        set.spawn(async move { mbr_testkit_http::oneshot(&app, req).await.status() });
    }
    let mut ok = 0;
    while let Some(status) = set.join_next().await {
        let status = status.unwrap();
        if status == StatusCode::OK {
            ok += 1;
        } else {
            assert_eq!(status, StatusCode::FORBIDDEN);
        }
    }
    assert_eq!(ok, 1);
}

#[test]
fn layer_refuses_bad_limits() {
    let origin = Url::parse(ORIGIN).unwrap();
    let auth = AuthState::builder(origin.clone())
        .store_with_passkeys(MemoryAuthStore::new())
        .passkeys(PasskeyConfig::builder(origin.clone()).finish().unwrap())
        .finish()
        .unwrap();
    assert!(ApprovalLayer::new(auth, ApprovalSpec::window(Duration::from_secs(3600))).is_err());
    let kc = FakeProvider::new(
        Url::parse("https://idp.test/realms/keel").unwrap(),
        Arc::new(FakeClock::new(std::time::SystemTime::now())) as Arc<dyn Clock>,
    );
    let plain = AuthState::builder(origin)
        .store(MemoryAuthStore::new())
        .provider(kc)
        .finish()
        .unwrap();
    assert!(ApprovalLayer::new(plain, ApprovalSpec::per_request()).is_err());
}
