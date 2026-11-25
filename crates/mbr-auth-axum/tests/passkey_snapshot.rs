//! 016 T035: a passkey sign-in carries the roles and groups snapshot from the user's most recent
//! provider sign-in, merged with the memberships the service assigned itself (FR-030, FR-040).
#![cfg(feature = "passkeys")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::routing::get;
use axum::{Json, Router};
use http::StatusCode;
use http::header::LOCATION;
use mbr_auth_axum::{AuthState, AuthedUser, routes};
use mbr_auth_core::{
    ClaimsConfig, GroupPath, Memberships, MemoryAuthStore, ScopedRole, UserDirectory as _, UserId,
};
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
    auth: AuthState,
    kc: FakeProvider,
}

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
        .clock(clock as Arc<dyn Clock>)
        .finish()
        .expect("auth state");
    let app = Router::new()
        .route("/whoami", get(whoami))
        .nest("/auth", routes(auth.clone()))
        .with_state(auth.clone());
    Fx { app, auth, kc }
}

fn json_of(res: &http::Response<bytes::Bytes>) -> Value {
    serde_json::from_slice(res.body()).unwrap_or_else(|_| panic!("json: {:?}", res.body()))
}

async fn provider_login(fx: &Fx, jar: &mut SessionJar, claims: ClaimsBuilder, code: &str) {
    let started = jar.get(&fx.app, "/auth/login").await;
    assert_eq!(started.status(), StatusCode::SEE_OTHER);
    let authorize = Url::parse(started.headers()[LOCATION].to_str().unwrap()).unwrap();
    let state = authorize
        .query_pairs()
        .find(|(k, _)| k == "state")
        .unwrap()
        .1
        .into_owned();
    fx.kc.stage_code(code, claims.build());
    let back = jar
        .get(
            &fx.app,
            &format!("/auth/callback?code={code}&state={state}"),
        )
        .await;
    assert_eq!(back.status(), StatusCode::SEE_OTHER, "{:?}", back.body());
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
    assert_eq!(
        finished.status(),
        StatusCode::CREATED,
        "{:?}",
        finished.body()
    );
}

async fn passkey_login(fx: &Fx, authn: &mut SoftAuthenticator) -> SessionJar {
    let mut jar = SessionJar::new();
    let started = jar
        .post_json(&fx.app, "/auth/passkeys/login/start", &json!({}))
        .await;
    assert_eq!(started.status(), StatusCode::OK, "{:?}", started.body());
    let body = json_of(&started);
    let options: RequestChallengeResponse =
        serde_json::from_value(json!({"publicKey": body["publicKey"]})).unwrap();
    let credential = authn.authenticate(&Url::parse(ORIGIN).unwrap(), &options);
    let done = jar
        .post_json(
            &fx.app,
            "/auth/passkeys/login/finish",
            &json!({"challengeId": body["challengeId"], "credential": credential}),
        )
        .await;
    assert_eq!(done.status(), StatusCode::OK, "{:?}", done.body());
    assert_eq!(json_of(&done)["provider"], "passkey");
    jar
}

async fn who(fx: &Fx, jar: &mut SessionJar) -> Value {
    let res = jar.get(&fx.app, "/whoami").await;
    assert_eq!(res.status(), StatusCode::OK, "{:?}", res.body());
    json_of(&res)
}

fn keycloak(sub: &str, realm: &[&str], groups: &[&str]) -> ClaimsBuilder {
    ClaimsBuilder::new(sub).keycloak(realm, &[("keel", &["deploy"])], groups)
}

#[tokio::test]
async fn passkey_login_reuses_the_last_provider_snapshot_plus_assigned() {
    let fx = fixture();
    let mut authn = SoftAuthenticator::new(SoftAuthenticatorOptions::seeded(7));

    let mut jar = SessionJar::new();
    provider_login(
        &fx,
        &mut jar,
        keycloak("alice", &["keel-admin"], &["/ops/oncall"]),
        "c1",
    )
    .await;
    let via_provider = who(&fx, &mut jar).await;
    assert_eq!(
        via_provider["roles"],
        json!(["keel:deploy", "realm:keel-admin"])
    );
    assert_eq!(via_provider["groups"], json!(["/ops/oncall"]));
    register(&fx, &mut jar, &mut authn).await;

    // Same identity shape from the passkey alone.
    let mut pk = passkey_login(&fx, &mut authn).await;
    let via_passkey = who(&fx, &mut pk).await;
    assert_eq!(via_passkey, via_provider);

    // Service-assigned memberships merge into the passkey session too.
    let user: UserId = via_passkey["id"].as_str().unwrap().parse().unwrap();
    let mut assigned = Memberships::default();
    assigned.roles.insert(ScopedRole::provider("billing"));
    assigned
        .groups
        .insert(GroupPath::parse("/finance").unwrap());
    fx.auth.users.assign(&user, &assigned).await.unwrap();
    let merged = who(&fx, &mut pk).await;
    assert_eq!(
        merged["roles"],
        json!(["realm:billing", "keel:deploy", "realm:keel-admin"])
    );
    assert_eq!(merged["groups"], json!(["/finance", "/ops/oncall"]));

    // A later provider sign-in replaces the snapshot; the next passkey sign-in sees the new one.
    let mut jar2 = SessionJar::new();
    provider_login(&fx, &mut jar2, keycloak("alice", &[], &["/dev"]), "c2").await;
    let mut pk2 = passkey_login(&fx, &mut authn).await;
    let refreshed = who(&fx, &mut pk2).await;
    assert_eq!(refreshed["roles"], json!(["realm:billing", "keel:deploy"]));
    assert_eq!(refreshed["groups"], json!(["/dev", "/finance"]));
}
