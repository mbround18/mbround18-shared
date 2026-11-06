//! T063: `BearerLayer` status/header mapping and the `Credential` extractor.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::unused_async_trait_impl
)]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::body::Body;
use axum::{Json, Router};
use common::{ISSUER, ORIGIN, fixture, get, issue, json};
use http::StatusCode;
use http::header::{AUTHORIZATION, CACHE_CONTROL, COOKIE, WWW_AUTHENTICATE};
use mbr_auth_axum::{
    ApiKeyId, ApiKeyResolver, AuthState, BearerClaims, BearerLayer, Credential, CurrentPrincipal,
    Principal,
};
use mbr_auth_core::{AuthError, SessionScope};
use mbr_auth_jwt::{
    AccessTokenConfig, AccessTokenVerifier, JwksCache, JwksConfig, JwksFetch, JwtError,
};
use mbr_auth_testkit::{ClaimsBuilder, FakeClock, FakeProvider, Forgery};
use mbr_testkit_http::oneshot;
use secrecy::{ExposeSecret as _, SecretString};
use url::Url;

const RESOURCE: &str = "https://app.example/mcp";
const METADATA: &str = "https://app.example/.well-known/oauth-protected-resource";

/// Serves the fake's JWKS in-process; `fail` makes every fetch a 500.
#[derive(Clone)]
struct ProviderFetch {
    fake: FakeProvider,
    fail: Arc<AtomicBool>,
}

impl JwksFetch for ProviderFetch {
    async fn fetch(&self, _url: &Url) -> Result<Vec<u8>, JwtError> {
        self.fake.record_fetch();
        if self.fail.load(Ordering::SeqCst) {
            return Err(JwtError::JwksUnavailable("jwks answered 500".into()));
        }
        Ok(self.fake.jwks().to_string().into_bytes())
    }
}

struct Bearer {
    fake: FakeProvider,
    fail: Arc<AtomicBool>,
    app: Router,
}

fn bearer_app(required: &[&str]) -> Bearer {
    let clock = Arc::new(FakeClock::new(std::time::SystemTime::now()));
    let issuer = Url::parse(ISSUER).unwrap();
    let fake = FakeProvider::new(issuer.clone(), clock.clone());
    let fail = Arc::new(AtomicBool::new(false));
    let fetch = ProviderFetch {
        fake: fake.clone(),
        fail: Arc::clone(&fail),
    };
    let cache = Arc::new(JwksCache::new(
        JwksConfig::new(fake.jwks_url(), ISSUER),
        fetch,
        clock.clone(),
    ));
    let cfg = AccessTokenConfig::new(issuer, Url::parse(RESOURCE).unwrap())
        .required_scopes(required.iter().copied());
    let verifier = Arc::new(AccessTokenVerifier::new(cfg, cache, clock).unwrap());
    let app =
        Router::new()
            .route(
                "/mcp",
                axum::routing::get(
                    |BearerClaims(c): BearerClaims,
                     principal: axum::Extension<CurrentPrincipal>| async move {
                        Json(serde_json::json!({
                            "sub": c.subject,
                            "scopes": c.scopes,
                            "principal": principal.0.0.id(),
                            "bearer": matches!(*principal.0.0, Principal::Bearer(_)),
                        }))
                    },
                ),
            )
            .layer(BearerLayer::new(verifier));
    Bearer { fake, fail, app }
}

fn token(fake: &FakeProvider, scope: &str) -> SecretString {
    fake.access_token(ClaimsBuilder::new("svc").aud(RESOURCE).scope(scope).build())
}

fn with_bearer(path: &str, token: &str) -> http::Request<Body> {
    let mut req = get(path);
    req.headers_mut()
        .insert(AUTHORIZATION, format!("Bearer {token}").parse().unwrap());
    req
}

fn challenge(res: &http::Response<bytes::Bytes>) -> String {
    res.headers()
        .get(WWW_AUTHENTICATE)
        .expect("WWW-Authenticate")
        .to_str()
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn valid_token_passes_claims_and_principal() {
    let b = bearer_app(&["mcp"]);
    let res = oneshot(
        &b.app,
        with_bearer("/mcp", token(&b.fake, "mcp read").expose_secret()),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK, "{:?}", res.body());
    let body = json(&res);
    assert_eq!(body["sub"], "svc");
    assert_eq!(body["scopes"], serde_json::json!(["mcp", "read"]));
    assert_eq!(body["principal"], "svc");
    assert_eq!(body["bearer"], true);
}

#[tokio::test]
async fn missing_header_is_401_with_bare_challenge() {
    let b = bearer_app(&[]);
    let res = oneshot(&b.app, get("/mcp")).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(res.headers().get(CACHE_CONTROL).unwrap(), "no-store");
    assert_eq!(
        challenge(&res),
        format!("Bearer resource_metadata=\"{METADATA}\"")
    );
    let body = json(&res);
    assert_eq!(body["code"], "unauthenticated");
    assert!(
        body.get("loginUrl").is_none(),
        "machine clients get no loginUrl"
    );
    assert_eq!(b.fake.fetch_count(), 0);
}

#[tokio::test]
async fn forged_or_expired_token_is_401_invalid_token() {
    let b = bearer_app(&[]);
    for (forgery, reason) in [
        (Forgery::Expired, "expired"),
        (Forgery::WrongKey, "signature"),
        (Forgery::AlgNone, "alg_not_allowed"),
        (Forgery::WrongIssuer, "issuer"),
    ] {
        let forged = b
            .fake
            .forge(ClaimsBuilder::new("svc").aud(RESOURCE).build(), forgery);
        let res = oneshot(&b.app, with_bearer("/mcp", forged.expose_secret())).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "{forgery:?}");
        assert_eq!(json(&res)["code"], "invalid_token", "{forgery:?}");
        assert_eq!(
            challenge(&res),
            format!(
                "Bearer resource_metadata=\"{METADATA}\", error=\"invalid_token\", error_description=\"{reason}\""
            ),
            "{forgery:?}"
        );
    }
    // A bearer with the wrong scheme or an empty token is also "missing" or invalid, never a cookie fallback.
    let mut req = get("/mcp");
    req.headers_mut()
        .insert(AUTHORIZATION, "Basic abc".parse().unwrap());
    assert_eq!(
        oneshot(&b.app, req).await.status(),
        StatusCode::UNAUTHORIZED
    );
    let res = oneshot(&b.app, with_bearer("/mcp", "")).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(json(&res)["code"], "invalid_token");
}

#[tokio::test]
async fn missing_required_scope_is_403_insufficient_scope() {
    let b = bearer_app(&["mcp", "admin"]);
    let res = oneshot(
        &b.app,
        with_bearer("/mcp", token(&b.fake, "mcp").expose_secret()),
    )
    .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(json(&res)["code"], "insufficient_scope");
    assert_eq!(
        challenge(&res),
        format!(
            "Bearer resource_metadata=\"{METADATA}\", error=\"insufficient_scope\", scope=\"mcp admin\""
        )
    );
}

#[tokio::test]
async fn jwks_down_without_cached_keys_is_502_without_challenge() {
    let b = bearer_app(&[]);
    b.fail.store(true, Ordering::SeqCst);
    let res = oneshot(
        &b.app,
        with_bearer("/mcp", token(&b.fake, "x").expose_secret()),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_GATEWAY);
    assert_eq!(json(&res)["code"], "upstream_unavailable");
    assert!(res.headers().get(WWW_AUTHENTICATE).is_none());

    // Once keys are cached, the issuer going away does not matter.
    b.fail.store(false, Ordering::SeqCst);
    let res = oneshot(
        &b.app,
        with_bearer("/mcp", token(&b.fake, "x").expose_secret()),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    b.fail.store(true, Ordering::SeqCst);
    let res = oneshot(
        &b.app,
        with_bearer("/mcp", token(&b.fake, "x").expose_secret()),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
}

#[tokio::test]
async fn bearer_claims_without_the_layer_is_401() {
    let app = Router::new().route(
        "/raw",
        axum::routing::get(|BearerClaims(c): BearerClaims| async move { c.subject.clone() }),
    );
    let res = oneshot(&app, get("/raw")).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

// ---- Credential / ApiKeyResolver ------------------------------------------------------------

/// Knows one key; `down` turns every lookup into an upstream failure.
#[derive(Clone)]
struct Keys {
    down: Arc<AtomicBool>,
}

impl ApiKeyResolver for Keys {
    async fn resolve(&self, key: &SecretString) -> Result<Option<ApiKeyId>, AuthError> {
        if self.down.load(Ordering::SeqCst) {
            return Err(AuthError::upstream(std::io::Error::other("key store down")));
        }
        Ok((key.expose_secret() == "sk_live_good").then(|| ApiKeyId("key-1".to_owned())))
    }
}

fn credential_router(auth: &AuthState) -> Router {
    Router::new()
        .route(
            "/api/cred",
            axum::routing::get(|cred: Credential| async move {
                match cred {
                    Credential::Session(s) => format!("session:{}", s.user_id.as_str()),
                    Credential::ApiKey(id) => format!("apikey:{}", id.0),
                    other => format!("other:{}", other.id()),
                }
            }),
        )
        .route(
            "/api/who",
            axum::routing::get(|p: axum::Extension<CurrentPrincipal>| async move { p.0.0.id() }),
        )
        .layer(auth.principal_layer())
        .with_state(auth.clone())
}

#[tokio::test]
async fn credential_prefers_bearer_api_key_over_cookie() {
    let down = Arc::new(AtomicBool::new(false));
    let keys = Keys {
        down: Arc::clone(&down),
    };
    let fx = fixture(true, |b| b.api_keys(keys));
    let app = credential_router(&fx.auth);
    let (token, _) = issue(&fx, "alice", SessionScope::Full).await;
    let cookie = format!("__Host-session={}", token.expose_secret());

    // Cookie only → session.
    let mut req = get("/api/cred");
    req.headers_mut().insert(COOKIE, cookie.parse().unwrap());
    let res = oneshot(&app, req).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(res.body().starts_with(b"session:"), "{:?}", res.body());

    // Both → the API key wins.
    let mut req = with_bearer("/api/cred", "sk_live_good");
    req.headers_mut().insert(COOKIE, cookie.parse().unwrap());
    let res = oneshot(&app, req).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.body().as_ref(), b"apikey:key-1");

    // The principal layer agrees.
    let res = oneshot(&app, with_bearer("/api/who", "sk_live_good")).await;
    assert_eq!(res.body().as_ref(), b"key-1");
    let res = oneshot(&app, with_bearer("/api/who", "sk_live_bad")).await;
    assert_eq!(res.body().as_ref(), b"anonymous");

    // Unknown key → 401 without loginUrl, even with a valid cookie alongside.
    let mut req = with_bearer("/api/cred", "sk_live_bad");
    req.headers_mut().insert(COOKIE, cookie.parse().unwrap());
    let res = oneshot(&app, req).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let body = json(&res);
    assert_eq!(body["code"], "unauthenticated");
    assert!(body.get("loginUrl").is_none(), "{body}");

    // No credential at all → 401 with loginUrl (a browser).
    let res = oneshot(&app, get("/api/cred")).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(json(&res)["loginUrl"], "/auth/login");

    // Store down → 502.
    down.store(true, Ordering::SeqCst);
    let res = oneshot(&app, with_bearer("/api/cred", "sk_live_good")).await;
    assert_eq!(res.status(), StatusCode::BAD_GATEWAY);
    assert_eq!(json(&res)["code"], "upstream_unavailable");
    // ...but the principal layer never rejects.
    let res = oneshot(&app, with_bearer("/api/who", "sk_live_good")).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.body().as_ref(), b"anonymous");
}

#[tokio::test]
async fn bearer_without_a_resolver_is_a_config_error() {
    let fx = fixture(true, |b| b);
    let app = credential_router(&fx.auth);
    let res = oneshot(&app, with_bearer("/api/cred", "sk_live_good")).await;
    assert_eq!(res.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(json(&res)["code"], "invalid_config");
    // Without a resolver the principal layer falls back to the cookie path.
    let res = oneshot(&app, with_bearer("/api/who", "sk_live_good")).await;
    assert_eq!(res.body().as_ref(), b"anonymous");
    let _ = ORIGIN;
}
