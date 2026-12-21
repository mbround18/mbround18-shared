#![allow(clippy::unwrap_used, clippy::expect_used)]
//! User story 1: a client registers, the person approves, the client calls with its token.

mod common;

use std::time::Duration;

use common::*;
use mbr_auth_server::{
    AuthorizeOutcome, AuthzError, ClientRegistration, Decision, RefreshRequest, ScopeSet,
};
use secrecy::ExposeSecret;

#[tokio::test]
async fn whole_flow() {
    let clock = clock();
    let server = server(&clock);
    let (flow, tokens) = tokens(&server, "alice", Some("lore:write")).await;
    assert!(tokens.access_token.expose_secret().starts_with("mat_"));
    assert!(tokens.refresh_token.expose_secret().starts_with("mrt_"));
    assert_eq!(tokens.expires_in, 3600);
    assert_eq!(tokens.scope.to_string(), "lore:write");
    assert!(
        !format!("{tokens:?}").contains("mat_"),
        "Debug hides tokens"
    );

    let who = server
        .verify(&tokens.access_token, &resource())
        .await
        .unwrap();
    assert_eq!(who.subject, "alice");
    assert_eq!(who.client_name, "Test client");
    assert!(who.has("lore:read"), "inclusion: write grants read");
    assert!(!who.has("admin"));

    clock.advance(Duration::from_secs(60));
    let next = server
        .refresh(RefreshRequest::new(
            tokens.refresh_token.clone(),
            flow.client_id.clone(),
        ))
        .await
        .unwrap();
    assert_ne!(
        next.access_token.expose_secret(),
        tokens.access_token.expose_secret()
    );
    assert!(server.verify(&next.access_token, &resource()).await.is_ok());

    let grants = server.grants_for("alice").await.unwrap();
    assert_eq!(grants.len(), 1);
    assert_eq!(grants[0].client_name, "Test client");
}

#[tokio::test]
async fn default_scopes_when_none_requested() {
    let clock = clock();
    let server = server(&clock);
    let (_, tokens) = tokens(&server, "alice", None).await;
    assert_eq!(tokens.scope.to_string(), "lore:read");
}

#[tokio::test]
async fn consent_view_shows_text_and_host() {
    let clock = clock();
    let server = server(&clock);
    let client = common::register(&server).await;
    let verifier = mbr_auth_core::pkce::Verifier::new(&mbr_testkit::FakeRandom::from_seed(3));
    let req = pending(&server, &client, &verifier, Some("lore:read lore:write")).await;
    let view = server.consent_view(&req, None).await.unwrap();
    assert_eq!(view.client_name, "Test client");
    assert_eq!(view.client_host, "localhost");
    assert_eq!(view.scopes.len(), 2);
    assert_eq!(view.scopes[0].description, "Read your lore");
    assert!(view.scopes.iter().all(|s| !s.already_granted));
}

#[tokio::test]
async fn deny_sends_access_denied() {
    let clock = clock();
    let server = server(&clock);
    let client = common::register(&server).await;
    let verifier = mbr_auth_core::pkce::Verifier::new(&mbr_testkit::FakeRandom::from_seed(3));
    let req = pending(&server, &client, &verifier, None).await;
    let back = server.decide(&req, Decision::Deny).await.unwrap();
    assert_eq!(query(&back, "error").as_deref(), Some("access_denied"));
    assert_eq!(query(&back, "state").as_deref(), Some("st-1"));
    assert!(
        server.decide(&req, Decision::Deny).await.is_err(),
        "decided once"
    );
}

#[tokio::test]
async fn approve_fewer_scopes_never_more() {
    let clock = clock();
    let server = server(&clock);
    let client = common::register(&server).await;
    let verifier = mbr_auth_core::pkce::Verifier::new(&mbr_testkit::FakeRandom::from_seed(3));
    let req = pending(&server, &client, &verifier, Some("lore:read")).await;
    let wider = Decision::Approve {
        subject: "alice".into(),
        scopes: Some(ScopeSet::parse("lore:read admin").unwrap()),
        extra: serde_json::Value::Null,
    };
    assert!(matches!(
        server.decide(&req, wider).await,
        Err(AuthzError::InvalidScope(_))
    ));
}

#[tokio::test]
async fn untrusted_redirects_are_shown_not_followed() {
    let clock = clock();
    let server = server(&clock);
    let client = common::register(&server).await;
    let verifier = mbr_auth_core::pkce::Verifier::new(&mbr_testkit::FakeRandom::from_seed(3));
    let mut p = params(&client, &verifier, None);
    p.redirect_uri = Some("https://evil.test/cb".into());
    assert!(matches!(
        server.authorize(p).await,
        AuthorizeOutcome::ShowError { .. }
    ));
    let mut p = params("nobody", &verifier, None);
    p.redirect_uri = Some(REDIRECT.into());
    assert!(matches!(
        server.authorize(p).await,
        AuthorizeOutcome::ShowError { .. }
    ));
}

type Change = fn(&mut mbr_auth_server::AuthorizeParams);

#[tokio::test]
async fn bad_requests_go_back_to_the_client() {
    let clock = clock();
    let server = server(&clock);
    let client = common::register(&server).await;
    let verifier = mbr_auth_core::pkce::Verifier::new(&mbr_testkit::FakeRandom::from_seed(3));
    let cases: [(&str, Change); 5] = [
        ("invalid_request", |p| p.code_challenge = None),
        ("invalid_request", |p| {
            p.code_challenge_method = Some("plain".into());
        }),
        ("invalid_scope", |p| p.scope = Some("nope".into())),
        ("invalid_target", |p| {
            p.resource = Some("https://other.test/mcp".into());
        }),
        ("invalid_request", |p| {
            p.response_type = Some("token".into());
        }),
    ];
    for (code, change) in cases {
        let mut p = params(&client, &verifier, None);
        change(&mut p);
        match server.authorize(p).await {
            AuthorizeOutcome::RedirectError(url) => {
                assert_eq!(query(&url, "error").as_deref(), Some(code));
                assert!(url.as_str().starts_with(REDIRECT));
            }
            other => panic!("{code}: expected a redirect, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn registration_rules() {
    let clock = clock();
    let server = server(&clock);
    for bad in [
        ClientRegistration::new(Vec::<String>::new()),
        ClientRegistration::new(["http://example.com/cb"]),
        ClientRegistration::new(["cursor://cb"]),
        ClientRegistration::new([REDIRECT]).name("x".repeat(101)),
    ] {
        assert!(server.register(bad).await.is_err());
    }
    let mut confidential = ClientRegistration::new([REDIRECT]);
    confidential.token_endpoint_auth_method = Some("client_secret_basic".into());
    assert!(matches!(
        server.register(confidential).await,
        Err(AuthzError::InvalidClientMetadata(_))
    ));
    let named = server
        .register(ClientRegistration::new(["https://app.test/cb"]))
        .await
        .unwrap();
    assert_eq!(
        named.name, "app.test",
        "the host stands in for a missing name"
    );
}

#[tokio::test]
async fn metadata_documents() {
    let clock = clock();
    let server = server(&clock);
    let meta = server.metadata();
    assert_eq!(meta["issuer"], "https://svc.test");
    assert_eq!(
        meta["authorization_endpoint"],
        "https://svc.test/oauth/authorize"
    );
    assert_eq!(
        meta["code_challenge_methods_supported"],
        serde_json::json!(["S256"])
    );
    assert_eq!(
        meta["scopes_supported"],
        serde_json::json!(["admin", "lore:read", "lore:write"])
    );
    assert!(meta["registration_endpoint"].is_string());
    let prm = server.protected_resource_metadata(&resource()).unwrap();
    assert_eq!(prm["resource"], RESOURCE);
    assert_eq!(
        prm["authorization_servers"],
        serde_json::json!(["https://svc.test"])
    );
    assert_eq!(
        server.resource_metadata_url(&resource()),
        "https://svc.test/.well-known/oauth-protected-resource/mcp"
    );
}

#[test]
fn builder_refuses_bad_config() {
    let clock = clock();
    let http = mbr_auth_server::AuthorizationServer::builder(
        url::Url::parse("http://svc.test").unwrap(),
        resource(),
    )
    .scope("a", "A")
    .consent(Page)
    .store(mbr_auth_server::MemGrantStore::new())
    .finish();
    assert!(matches!(http, Err(AuthzError::Config(_))));
    let looped = builder(&clock)
        .scope("x", "X")
        .includes(["y"])
        .scope("y", "Y")
        .includes(["x"])
        .finish();
    assert!(looped.unwrap_err().to_string().contains("loops"));
}
