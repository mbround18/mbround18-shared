//! The login journey through the example router, in memory, against the `FakeProvider` and a
//! `SoftAuthenticator`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::unused_async_trait_impl
)]

use std::sync::Arc;

use axum::body::Body;
use example_service::{app_with_auth, auth};
use http::header::{AUTHORIZATION, LOCATION, WWW_AUTHENTICATE};
use http::{Request, StatusCode};
use mbr_auth_jwt::{JwksFetch, JwtError};
use mbr_auth_passkeys::PasskeyConfig;
use mbr_auth_passkeys::proto::{CreationChallengeResponse, RequestChallengeResponse};
use mbr_auth_testkit::{
    ClaimsBuilder, FakeProvider, SessionJar, SoftAuthenticator, SoftAuthenticatorOptions,
    SystemClock,
};
use mbr_health::Readiness;
use mbr_testkit_http::oneshot;
use secrecy::ExposeSecret as _;
use serde_json::{Value, json};
use url::Url;

const ORIGIN: &str = "https://app.example";
const ISSUER: &str = "https://idp.example/realms/demo";

fn origin() -> Url {
    Url::parse(ORIGIN).unwrap()
}

fn passkeys() -> PasskeyConfig {
    PasskeyConfig::builder(origin())
        .finish()
        .expect("passkey config")
}

fn fixture() -> (FakeProvider, axum::Router) {
    let fake = FakeProvider::new(Url::parse(ISSUER).unwrap(), Arc::new(SystemClock));
    let state = auth::state(Some(fake.clone()), Some(passkeys()), origin()).expect("auth state");
    (fake, app_with_auth(Readiness::flags(&[]), &state))
}

fn body(res: &http::Response<bytes::Bytes>) -> Value {
    serde_json::from_slice(res.body()).unwrap()
}

async fn login(fake: &FakeProvider, app: &axum::Router, sub: &str, code: &str) -> SessionJar {
    let mut jar = SessionJar::new();
    let started = jar.get(app, "/auth/login?return_to=/app").await;
    assert_eq!(started.status(), StatusCode::SEE_OTHER);
    let state = location(&started)
        .query_pairs()
        .find(|(k, _)| k == "state")
        .unwrap()
        .1
        .into_owned();
    fake.stage_code(
        code,
        ClaimsBuilder::new(sub)
            .email(&format!("{sub}@example.com"))
            .build(),
    );
    let back = jar
        .get(app, &format!("/auth/callback?code={code}&state={state}"))
        .await;
    assert_eq!(back.status(), StatusCode::SEE_OTHER, "{:?}", back.body());
    jar
}

async fn register(
    app: &axum::Router,
    jar: &mut SessionJar,
    authn: &mut SoftAuthenticator,
) -> Value {
    let started = jar
        .post_json(app, "/auth/passkeys/register/start", &json!({}))
        .await;
    assert_eq!(started.status(), StatusCode::OK, "{:?}", started.body());
    let start = body(&started);
    let options: CreationChallengeResponse =
        serde_json::from_value(json!({"publicKey": start["publicKey"]})).unwrap();
    let credential = authn.register(&origin(), &options);
    let finished = jar
        .post_json(
            app,
            "/auth/passkeys/register/finish",
            &json!({"challengeId": start["challengeId"], "nickname": "laptop", "credential": credential}),
        )
        .await;
    assert_eq!(
        finished.status(),
        StatusCode::CREATED,
        "{:?}",
        finished.body()
    );
    body(&finished)
}

async fn passkey_login(
    app: &axum::Router,
    jar: &mut SessionJar,
    authn: &mut SoftAuthenticator,
) -> http::Response<bytes::Bytes> {
    let started = jar
        .post_json(app, "/auth/passkeys/login/start", &json!({}))
        .await;
    assert_eq!(started.status(), StatusCode::OK, "{:?}", started.body());
    let start = body(&started);
    let options: RequestChallengeResponse =
        serde_json::from_value(json!({"publicKey": start["publicKey"]})).unwrap();
    let credential = authn.authenticate(&origin(), &options);
    jar.post_json(
        app,
        "/auth/passkeys/login/finish",
        &json!({"challengeId": start["challengeId"], "credential": credential}),
    )
    .await
}

#[tokio::test]
async fn passkey_registration_then_passkey_only_sign_in() {
    let (fake, app) = fixture();
    let mut jar = login(&fake, &app, "bob", "code-2").await;
    let mut authn = SoftAuthenticator::new(SoftAuthenticatorOptions::seeded(42));

    let registered = register(&app, &mut jar, &mut authn).await;
    assert_eq!(registered["credential"]["nickname"], "laptop");
    assert_eq!(registered["recoveryCodes"].as_array().unwrap().len(), 10);

    let mut req = Request::post("/auth/logout").body(Body::empty()).unwrap();
    *req.headers_mut() = jar.headers();
    assert_eq!(jar.send(&app, req).await.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        jar.get(&app, "/api/me").await.status(),
        StatusCode::UNAUTHORIZED
    );

    let res = passkey_login(&app, &mut jar, &mut authn).await;
    assert_eq!(res.status(), StatusCode::OK, "{:?}", res.body());
    assert_eq!(body(&res)["provider"], "passkey");
    let me = jar.get(&app, "/api/me").await;
    assert_eq!(me.status(), StatusCode::OK);
    assert_eq!(body(&me)["userId"], format!("{ISSUER}#bob"));
    assert_eq!(body(&me)["email"], "bob@example.com");
}

#[tokio::test]
async fn passkey_only_deployment_has_no_oidc_login() {
    let state = auth::state(None::<FakeProvider>, Some(passkeys()), origin()).expect("auth state");
    let app = app_with_auth(Readiness::flags(&[]), &state);
    let mut jar = SessionJar::new();

    let res = jar.get(&app, "/auth/login").await;
    assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body(&res)["code"], "provider_unavailable");

    let res = jar.get(&app, "/api/me").await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(body(&res)["loginUrl"], "/auth/passkeys/login/start");

    // Without a session or a Set-Cookie there is nothing to limit by: no ConnectInfo in memory,
    // so the sign-in rate limit keys to None and lets the request through.
    let res = jar
        .post_json(&app, "/auth/passkeys/login/start", &json!({}))
        .await;
    assert_eq!(res.status(), StatusCode::OK, "{:?}", res.body());
}

#[tokio::test]
async fn neither_login_nor_passkeys_is_a_config_error() {
    let err = auth::state(None::<FakeProvider>, None, origin()).expect_err("must fail");
    assert!(err.to_string().contains("provider"), "{err}");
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
async fn passkeys_enabled_without_public_origin_is_a_config_error() {
    struct OnlyPasskeys;
    impl mbr_config::Lookup for OnlyPasskeys {
        fn get(&self, key: &str) -> Option<String> {
            (key == auth::PASSKEYS_ENABLED).then(|| "true".to_owned())
        }
        fn vars(&self) -> Vec<(String, String)> {
            vec![(auth::PASSKEYS_ENABLED.to_owned(), "true".to_owned())]
        }
    }
    let err = auth::from_env(&OnlyPasskeys, None)
        .await
        .expect_err("must fail");
    assert!(err.to_string().contains("PUBLIC_ORIGIN"), "{err}");
}

#[tokio::test]
async fn passkeys_only_from_env_builds_a_state() {
    struct PasskeysOnly;
    impl mbr_config::Lookup for PasskeysOnly {
        fn get(&self, key: &str) -> Option<String> {
            match key {
                auth::PASSKEYS_ENABLED => Some("1".to_owned()),
                auth::PUBLIC_ORIGIN => Some(ORIGIN.to_owned()),
                "PASSKEY_RP_NAME" => Some("Example".to_owned()),
                _ => None,
            }
        }
        fn vars(&self) -> Vec<(String, String)> {
            Vec::new()
        }
    }
    let (state, store) = auth::from_env(&PasskeysOnly, None)
        .await
        .unwrap()
        .expect("state");
    assert!(state.providers.is_empty());
    assert!(state.has_passkeys());
    assert_eq!(store.kind(), "memory");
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
    assert!(auth::from_env(&Empty, None).await.unwrap().is_none());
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
    let err = auth::from_env(&OnlyIssuer, None)
        .await
        .expect_err("must fail");
    assert!(err.to_string().contains("PUBLIC_ORIGIN"), "{err}");
}

#[tokio::test]
async fn database_url_picks_the_store() {
    use mbr_config::types::DatabaseConfig;
    use mbr_health::{HealthCheck as _, Status};

    let dir = tempfile::tempdir().unwrap();
    let url = format!("sqlite://{}/auth.db", dir.path().display());
    let store = auth::AuthStore::connect(Some(&DatabaseConfig::new(url.into())))
        .await
        .expect("sqlite store");
    assert_eq!(store.kind(), "sqlite");
    assert_eq!(store.check().await, Status::Up);
    // The store drives a full login journey exactly like the in-memory one.
    let fake = FakeProvider::new(Url::parse(ISSUER).unwrap(), Arc::new(SystemClock));
    let state = auth::state_with(store, Some(fake.clone()), Some(passkeys()), origin())
        .expect("auth state");
    let app = app_with_auth(Readiness::flags(&[]), &state);
    let mut jar = login(&fake, &app, "sqlite-user", "code-sqlite").await;
    let res = jar.get(&app, "/api/me").await;
    assert_eq!(res.status(), StatusCode::OK);

    let none = auth::AuthStore::connect(None).await.expect("memory");
    assert_eq!(none.kind(), "memory");
    assert_eq!(none.check().await, Status::Up);

    let err = auth::AuthStore::connect(Some(&DatabaseConfig::new(
        "mysql://db/app".to_owned().into(),
    )))
    .await
    .expect_err("unsupported scheme");
    assert!(err.to_string().contains("DATABASE_URL"), "{err}");
}

/// Serves the fake's JWKS in-process so `/api/admin` needs no network.
#[derive(Clone)]
struct FakeFetch(FakeProvider);

impl JwksFetch for FakeFetch {
    async fn fetch(&self, _url: &Url) -> Result<Vec<u8>, JwtError> {
        self.0.record_fetch();
        Ok(self.0.jwks().to_string().into_bytes())
    }
}

fn admin_fixture() -> (FakeProvider, axum::Router) {
    let fake = FakeProvider::new(Url::parse(ISSUER).unwrap(), Arc::new(SystemClock));
    let verifier = auth::bearer_verifier(
        Url::parse(ISSUER).unwrap(),
        fake.jwks_url(),
        origin(),
        FakeFetch(fake.clone()),
    )
    .expect("verifier");
    let state = auth::state(Some(fake.clone()), None, origin()).expect("auth state");
    let app = auth::with_admin(app_with_auth(Readiness::flags(&[]), &state), verifier);
    (fake, app)
}

async fn admin(app: &axum::Router, token: Option<&str>) -> http::Response<bytes::Bytes> {
    let mut req = Request::builder().uri("/api/admin");
    if let Some(token) = token {
        req = req.header(AUTHORIZATION, format!("Bearer {token}"));
    }
    oneshot(app, req.body(Body::empty()).unwrap()).await
}

#[tokio::test]
async fn admin_without_a_token_is_401_with_a_challenge() {
    let (_fake, app) = admin_fixture();
    let res = admin(&app, None).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(body(&res)["code"], "unauthenticated");
    assert_eq!(
        res.headers().get(WWW_AUTHENTICATE).unwrap(),
        &format!("Bearer resource_metadata=\"{ORIGIN}/.well-known/oauth-protected-resource\"")
    );
}

#[tokio::test]
async fn admin_without_the_admin_scope_is_403() {
    let (fake, app) = admin_fixture();
    let token = fake.access_token(ClaimsBuilder::new("svc").aud(ORIGIN).scope("read").build());
    let res = admin(&app, Some(token.expose_secret())).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN, "{:?}", res.body());
    assert_eq!(body(&res)["code"], "insufficient_scope");
    let challenge = res
        .headers()
        .get(WWW_AUTHENTICATE)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(
        challenge.contains("error=\"insufficient_scope\""),
        "{challenge}"
    );
    assert!(challenge.contains("scope=\"admin\""), "{challenge}");
}

#[tokio::test]
async fn admin_with_the_admin_scope_is_200() {
    let (fake, app) = admin_fixture();
    let token = fake.access_token(
        ClaimsBuilder::new("svc")
            .aud(ORIGIN)
            .scope("read admin")
            .extra("azp", "ops-cli")
            .build(),
    );
    let res = admin(&app, Some(token.expose_secret())).await;
    assert_eq!(res.status(), StatusCode::OK, "{:?}", res.body());
    let json = body(&res);
    assert_eq!(json["subject"], "svc");
    assert_eq!(json["clientId"], "ops-cli");
    assert_eq!(json["scopes"], serde_json::json!(["admin", "read"]));
    assert_eq!(fake.fetch_count(), 1, "one JWKS fetch fills the cache");

    // The cookie login is untouched by the bearer layer.
    let res = oneshot(
        &app,
        Request::builder()
            .uri("/api/me")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(body(&res)["loginUrl"], "/auth/login");
}

#[tokio::test]
async fn bearer_issuer_needs_a_jwks_url_and_a_resource() {
    let env = |pairs: &[(&str, &str)]| {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect::<std::collections::HashMap<_, _>>()
    };
    assert!(auth::bearer_from_env(&env(&[])).unwrap().is_none());
    let err = auth::bearer_from_env(&env(&[(auth::BEARER_ISSUER, ISSUER)])).unwrap_err();
    assert!(err.to_string().contains(auth::BEARER_JWKS_URL), "{err}");
    let err = auth::bearer_from_env(&env(&[
        (auth::BEARER_ISSUER, ISSUER),
        (auth::BEARER_JWKS_URL, "https://idp.example/jwks"),
    ]))
    .unwrap_err();
    assert!(err.to_string().contains(auth::BEARER_RESOURCE), "{err}");
    let ok = auth::bearer_from_env(&env(&[
        (auth::BEARER_ISSUER, ISSUER),
        (auth::BEARER_JWKS_URL, "https://idp.example/jwks"),
        (auth::PUBLIC_ORIGIN, ORIGIN),
    ]))
    .unwrap();
    assert!(ok.is_some());
}

/// The auth fixture plus `/graphql` behind the principal layer, as `main.rs` wires it.
async fn graphql_fixture() -> (FakeProvider, axum::Router) {
    let fake = FakeProvider::new(Url::parse(ISSUER).unwrap(), Arc::new(SystemClock));
    let state = auth::state(Some(fake.clone()), Some(passkeys()), origin()).expect("auth state");
    let flags = example_service::flags::store(std::collections::HashMap::<String, String>::new())
        .await
        .unwrap();
    let app = app_with_auth(Readiness::flags(&[]), &state)
        .merge(example_service::schema::router_with_auth(flags.clone(), Some(&state)).unwrap())
        .layer(mbr_flags::axum::FlagsLayer::new(flags));
    (fake, app)
}

const ME_QUERY: &str = "query Me { me { userId email displayName roles } greeting }";

#[tokio::test]
async fn graphql_me_without_a_session_is_unauthenticated() {
    let (_, app) = graphql_fixture().await;
    let mut jar = SessionJar::new();
    let res = jar
        .post_json(&app, "/graphql", &json!({ "query": ME_QUERY }))
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let body = body(&res);
    // Public fields still resolve; only `me` is nulled, with the sign-in code.
    assert_eq!(body["data"]["greeting"], "hello");
    assert_eq!(body["data"]["me"], Value::Null);
    assert_eq!(body["errors"][0]["path"], json!(["me"]));
    assert_eq!(body["errors"][0]["extensions"]["code"], "UNAUTHENTICATED");
}

#[tokio::test]
async fn graphql_me_matches_api_me_when_signed_in() {
    let (fake, app) = graphql_fixture().await;
    let mut jar = login(&fake, &app, "grace", "code-gql").await;
    let res = jar
        .post_json(&app, "/graphql", &json!({ "query": ME_QUERY }))
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let body = body(&res);
    assert!(body.get("errors").is_none(), "{body}");
    let rest = jar.get(&app, "/api/me").await;
    let rest: Value = serde_json::from_slice(rest.body()).unwrap();
    assert_eq!(body["data"]["me"], rest);
    assert_eq!(body["data"]["me"]["userId"], format!("{ISSUER}#grace"));
    assert_eq!(body["data"]["me"]["email"], "grace@example.com");
}

// ---- 016: declared guard and passkey approval on the example routes ----

fn kc_fixture() -> (FakeProvider, axum::Router) {
    let fake = FakeProvider::new(Url::parse(ISSUER).unwrap(), Arc::new(SystemClock))
        .with_claims_config(mbr_auth_core::ClaimsConfig::keycloak());
    let state = auth::state(Some(fake.clone()), Some(passkeys()), origin()).expect("auth state");
    (fake, app_with_auth(Readiness::flags(&[]), &state))
}

async fn kc_login(
    fake: &FakeProvider,
    app: &axum::Router,
    sub: &str,
    roles: &[&str],
    code: &str,
) -> SessionJar {
    let mut jar = SessionJar::new();
    let started = jar.get(app, "/auth/login").await;
    let state = location(&started)
        .query_pairs()
        .find(|(k, _)| k == "state")
        .unwrap()
        .1
        .into_owned();
    fake.stage_code(
        code,
        ClaimsBuilder::new(sub).keycloak(roles, &[], &[]).build(),
    );
    let back = jar
        .get(app, &format!("/auth/callback?code={code}&state={state}"))
        .await;
    assert_eq!(back.status(), StatusCode::SEE_OTHER, "{:?}", back.body());
    jar
}

#[tokio::test]
async fn ops_needs_the_admin_role() {
    let (fake, app) = kc_fixture();
    let anon = SessionJar::new().get(&app, "/api/ops").await;
    assert_eq!(anon.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(body(&anon)["code"], "unauthenticated");

    let mut bob = kc_login(&fake, &app, "bob", &["viewer"], "b1").await;
    let denied = bob.get(&app, "/api/ops").await;
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);
    assert_eq!(body(&denied)["code"], "insufficient_role");
    assert!(
        !String::from_utf8_lossy(denied.body()).contains("admin"),
        "denials never name the role"
    );

    let mut alice = kc_login(&fake, &app, "alice", &["admin"], "a1").await;
    let ok = alice.get(&app, "/api/ops").await;
    assert_eq!(ok.status(), StatusCode::OK, "{:?}", ok.body());
}

fn deploy_request(jar: &SessionJar, approval: Option<&str>) -> Request<Body> {
    let mut b = Request::builder()
        .method("POST")
        .uri("/api/deploy")
        .header(http::header::CONTENT_TYPE, "application/json")
        .header("x-csrf-token", jar.csrf().unwrap());
    if let Some(h) = approval {
        b = b.header("x-auth-approval", h);
    }
    b.body(Body::from(r#"{"release":"v2"}"#)).unwrap()
}

#[tokio::test]
async fn deploy_runs_only_with_a_passkey_approval_for_that_request() {
    use base64::Engine as _;
    let (fake, app) = kc_fixture();
    let mut jar = kc_login(&fake, &app, "alice", &[], "d1").await;

    let none = jar.send(&app, deploy_request(&jar, None)).await;
    assert_eq!(none.status(), StatusCode::FORBIDDEN);
    assert_eq!(body(&none)["code"], "passkey_required");

    let mut authn = SoftAuthenticator::new(SoftAuthenticatorOptions::seeded(16));
    register(&app, &mut jar, &mut authn).await;

    let challenged = jar.send(&app, deploy_request(&jar, None)).await;
    assert_eq!(challenged.status(), StatusCode::FORBIDDEN);
    let approval = &body(&challenged)["approval"];
    assert_eq!(body(&challenged)["code"], "approval_required");
    let options: RequestChallengeResponse =
        serde_json::from_value(json!({"publicKey": approval["publicKey"]})).unwrap();
    let credential = authn.authenticate(&origin(), &options);
    let header = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(
        serde_json::to_vec(
            &json!({"challengeId": approval["challengeId"], "credential": credential}),
        )
        .unwrap(),
    );

    let ok = jar.send(&app, deploy_request(&jar, Some(&header))).await;
    assert_eq!(ok.status(), StatusCode::OK, "{:?}", ok.body());
    assert_eq!(body(&ok)["deployed"]["release"], "v2");

    let replay = jar.send(&app, deploy_request(&jar, Some(&header))).await;
    assert_eq!(replay.status(), StatusCode::FORBIDDEN);
    assert_eq!(body(&replay)["code"], "approval_invalid");
}
