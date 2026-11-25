//! 016 T026: a Keycloak login over the real OIDC adapter leaves the session and `AuthedUser`
//! with the realm roles, client roles and groups; the directory's assigned set is merged in; a
//! Keycloak access token maps the same way through `bearer_memberships`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::unused_async_trait_impl
)]

use std::sync::Arc;

use axum::body::Body;
use axum::routing::get;
use axum::{Json, Router};
use http::StatusCode;
use http::header::AUTHORIZATION;
use mbr_auth_axum::{AuthState, AuthedUser, BearerLayer, routes};
use mbr_auth_core::{
    ClaimsConfig, GroupPath, MembershipMapping, Memberships, MemoryAuthStore, ScopedRole,
    UserDirectory, UserId,
};
use mbr_auth_jwt::{
    AccessTokenConfig, AccessTokenVerifier, JwksCache, JwksConfig, JwksFetch, JwtError,
};
use mbr_auth_oidc::{OidcConfig, OidcProvider};
use mbr_auth_testkit::{
    ClaimsBuilder, Clock, FakeClock, FakeProvider, SessionJar, wiremock_issuer,
};
use mbr_testkit_http::oneshot;
use serde_json::{Value, json};
use url::Url;

const ORIGIN: &str = "https://app.example";
const RESOURCE: &str = "https://app.example/api";

async fn whoami(user: AuthedUser) -> Json<Value> {
    let roles: Vec<String> = user
        .memberships
        .roles
        .iter()
        .map(ToString::to_string)
        .collect();
    let groups: Vec<&str> = user
        .memberships
        .groups
        .iter()
        .map(GroupPath::as_str)
        .collect();
    Json(json!({ "id": user.id(), "roles": roles, "groups": groups }))
}

fn keycloak_claims(sub: &str) -> ClaimsBuilder {
    ClaimsBuilder::new(sub).keycloak(
        &["keel-admin", "offline_access"],
        &[("keel", &["deploy"]), ("other", &["view"])],
        &["/ops/oncall", "/dev"],
    )
}

fn expected_roles() -> Vec<&'static str> {
    // Sorted by role name, then scope.
    vec![
        "keel:deploy",
        "realm:keel-admin",
        "realm:offline_access",
        "other:view",
    ]
}

#[tokio::test]
async fn session_and_authed_user_carry_keycloak_memberships_plus_assigned() {
    let clock = Arc::new(FakeClock::new(std::time::SystemTime::now()));
    let fake = FakeProvider::new(
        Url::parse("https://idp.test/realms/keel").unwrap(),
        Arc::clone(&clock) as Arc<dyn Clock>,
    );
    let mock = wiremock_issuer::start(&fake).await;
    let cfg = OidcConfig::builder(mock.base_url().clone(), fake.client_id())
        .redirect_url(Url::parse(&format!("{ORIGIN}/auth/callback")).unwrap())
        .claims(ClaimsConfig::keycloak())
        .finish()
        .expect("oidc config");
    let oidc = OidcProvider::discover(cfg, Arc::clone(&clock) as Arc<dyn Clock>)
        .await
        .expect("discover");
    let auth = AuthState::builder(Url::parse(ORIGIN).unwrap())
        .provider(oidc)
        .store(MemoryAuthStore::new())
        .clock(Arc::clone(&clock) as Arc<dyn Clock>)
        .finish()
        .expect("auth state");
    let app = Router::new()
        .route("/whoami", get(whoami))
        .nest("/auth", routes(auth.clone()))
        .with_state(auth.clone());

    let mut jar = SessionJar::new();
    let anon = jar.get(&app, "/whoami").await;
    assert_eq!(anon.status(), StatusCode::UNAUTHORIZED);

    let back = jar
        .login(&app, &mock, keycloak_claims("alice").build(), "/auth/login")
        .await;
    assert_eq!(back.status(), StatusCode::SEE_OTHER, "{:?}", back.body());

    let me = jar.get(&app, "/whoami").await;
    assert_eq!(me.status(), StatusCode::OK, "{:?}", me.body());
    let body: Value = serde_json::from_slice(me.body()).unwrap();
    assert_eq!(body["roles"], json!(expected_roles()));
    assert_eq!(body["groups"], json!(["/dev", "/ops/oncall"]));

    // A service-assigned membership is merged into every request's effective set.
    let user: UserId = body["id"].as_str().unwrap().parse().unwrap();
    let mut assigned = Memberships::default();
    assigned.roles.insert(ScopedRole::provider("billing"));
    auth.users.assign(&user, &assigned).await.unwrap();
    let me = jar.get(&app, "/whoami").await;
    let body: Value = serde_json::from_slice(me.body()).unwrap();
    assert!(
        body["roles"]
            .as_array()
            .unwrap()
            .contains(&json!("realm:billing")),
        "{body}"
    );
}

#[derive(Clone)]
struct ProviderFetch(FakeProvider);

impl JwksFetch for ProviderFetch {
    async fn fetch(&self, _url: &Url) -> Result<Vec<u8>, JwtError> {
        Ok(self.0.jwks().to_string().into_bytes())
    }
}

#[tokio::test]
async fn a_keycloak_access_token_maps_the_same_way() {
    let clock = Arc::new(FakeClock::new(std::time::SystemTime::now()));
    let issuer = Url::parse("https://idp.test/realms/keel").unwrap();
    let fake = FakeProvider::new(issuer.clone(), Arc::clone(&clock) as Arc<dyn Clock>);
    let cache = Arc::new(JwksCache::new(
        JwksConfig::new(fake.jwks_url(), issuer.as_str()),
        ProviderFetch(fake.clone()),
        Arc::clone(&clock) as Arc<dyn Clock>,
    ));
    let verifier = Arc::new(
        AccessTokenVerifier::new(
            AccessTokenConfig::new(issuer, Url::parse(RESOURCE).unwrap()),
            cache,
            Arc::clone(&clock) as Arc<dyn Clock>,
        )
        .unwrap(),
    );
    let auth = AuthState::builder(Url::parse(ORIGIN).unwrap())
        .provider(fake.clone())
        .in_memory()
        .clock(Arc::clone(&clock) as Arc<dyn Clock>)
        .bearer_memberships(MembershipMapping::keycloak())
        .finish()
        .expect("auth state");
    let app = Router::new()
        .route("/api/whoami", get(whoami))
        .layer(BearerLayer::new(verifier))
        .with_state(auth);

    let token = fake.access_token(keycloak_claims("svc").aud(RESOURCE).build());
    let req = http::Request::get("/api/whoami")
        .header(
            AUTHORIZATION,
            format!("Bearer {}", secrecy::ExposeSecret::expose_secret(&token)),
        )
        .body(Body::empty())
        .unwrap();
    let res = oneshot(&app, req).await;
    assert_eq!(res.status(), StatusCode::OK, "{:?}", res.body());
    let body: Value = serde_json::from_slice(res.body()).unwrap();
    assert_eq!(body["id"], "svc");
    assert_eq!(body["roles"], json!(expected_roles()));
    assert_eq!(body["groups"], json!(["/dev", "/ops/oncall"]));
}
