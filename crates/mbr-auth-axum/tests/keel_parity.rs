//! T082: fathom keel's realm-role mapping through the whole login flow. Keycloak-shaped claims
//! (`realm_access.roles`) for an owner, an admin, a plain member and a stranger go through
//! `/auth/login` → `/auth/callback` → `/auth/me`; the table in `docs/guides/auth-migration.md`
//! is this test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::Router;
use http::StatusCode;
use mbr_auth_axum::{AuthState, routes};
use mbr_auth_core::{ClaimsConfig, MemoryAuthStore};
use mbr_auth_testkit::{ClaimsBuilder, FakeClock, FakeProvider, SessionJar};
use url::Url;

const ORIGIN: &str = "https://fathom.example";
const ISSUER: &str = "https://kc.example/realms/fathom";

fn keel_claims_config() -> ClaimsConfig {
    // KEEL_OIDC_ROLE_CLAIM=realm_access.roles, OWNER_VALUES=fathom-owner,
    // ADMIN_VALUES=fathom-admin, USER_VALUES=fathom-user, ROLE_REQUIRED=true
    let mut cfg = ClaimsConfig::keycloak();
    cfg.roles.owner = vec!["fathom-owner".into()];
    cfg.roles.admin = vec!["fathom-admin".into()];
    cfg.roles.user = vec!["fathom-user".into()];
    cfg.roles = cfg.roles.require_mapped();
    cfg
}

fn app() -> (Router, FakeProvider) {
    let clock = Arc::new(FakeClock::new(std::time::SystemTime::now()));
    let fake = FakeProvider::new(Url::parse(ISSUER).unwrap(), clock)
        .with_claims_config(keel_claims_config());
    let auth = AuthState::builder(Url::parse(ORIGIN).unwrap())
        .provider(fake.clone())
        .store(MemoryAuthStore::new())
        .finish()
        .expect("auth state");
    (Router::new().nest("/auth", routes(auth)), fake)
}

async fn login(
    app: &Router,
    fake: &FakeProvider,
    realm_roles: &[&str],
) -> (StatusCode, serde_json::Value) {
    let mut jar = SessionJar::new();
    let started = jar.get(app, "/auth/login").await;
    let authorize = Url::parse(started.headers()["location"].to_str().unwrap()).unwrap();
    let state = authorize
        .query_pairs()
        .find(|(k, _)| k == "state")
        .unwrap()
        .1
        .into_owned();
    let code = format!("code-{}", realm_roles.join("-"));
    fake.stage_code(
        &code,
        ClaimsBuilder::new("sub-1")
            .email("member@example.com")
            .name("Member")
            .roles("realm_access.roles", realm_roles.iter().copied())
            .build(),
    );
    let back = jar
        .get(app, &format!("/auth/callback?code={code}&state={state}"))
        .await;
    if back.status() != StatusCode::SEE_OTHER {
        let status = back.status();
        return (status, serde_json::from_slice(&back.into_body()).unwrap());
    }
    let me = jar.get(app, "/auth/me").await;
    let status = me.status();
    (status, serde_json::from_slice(&me.into_body()).unwrap())
}

#[tokio::test]
async fn keel_realm_roles_map_the_same_way() {
    let (app, fake) = app();
    // (realm roles, keel instance_role, our identity.roles)
    let rows: [(&[&str], &str, &[&str]); 4] = [
        (
            &["fathom-owner", "fathom-user", "offline_access"],
            "owner",
            &["owner", "user"],
        ),
        (
            &["fathom-admin", "fathom-user"],
            "admin",
            &["admin", "user"],
        ),
        (&["fathom-user"], "user", &["user"]),
        (
            &["fathom-admin", "fathom-owner"],
            "owner",
            &["owner", "admin"],
        ),
    ];
    for (realm, keel_role, ours) in rows {
        let (status, body) = login(&app, &fake, realm).await;
        assert_eq!(status, StatusCode::OK, "{realm:?}");
        let roles: Vec<&str> = body["identity"]["roles"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(roles, ours, "{realm:?}");
        assert_eq!(
            roles[0], keel_role,
            "most privileged role first = keel instance_role"
        );
        assert_eq!(body["userId"], format!("{ISSUER}#sub-1"));
        assert_eq!(body["identity"]["displayName"], "Member");
    }

    // KEEL_OIDC_ROLE_REQUIRED=true: a member of the realm with none of the values is refused.
    let (status, body) = login(&app, &fake, &["offline_access"]).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["code"], "not_a_member");
}
