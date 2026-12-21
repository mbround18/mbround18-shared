//! Shared fixtures: a server over `MemGrantStore` with a fake clock and seeded randomness.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::time::{Duration, UNIX_EPOCH};

use mbr_auth_core::pkce::Verifier;
use mbr_auth_server::{
    AuthorizationServer, AuthorizeOutcome, AuthorizeParams, ClientRegistration, CodeExchange,
    Consent, ConsentRequest, Decision, MemGrantStore, TokenResponse,
};
use mbr_testkit::{FakeClock, FakeRandom};
use secrecy::SecretString;
use url::Url;

pub(crate) const RESOURCE: &str = "https://svc.test/mcp";
pub(crate) const REDIRECT: &str = "http://localhost:5555/cb";

/// Sends people to `https://svc.test/consent?req=<id>`.
pub(crate) struct Page;

impl Consent for Page {
    fn start(&self, request: &ConsentRequest) -> Url {
        Url::parse(&format!("https://svc.test/consent?req={}", request.id)).unwrap()
    }
}

pub(crate) fn clock() -> FakeClock {
    FakeClock::new(UNIX_EPOCH + Duration::from_secs(1_700_000_000))
}

pub(crate) fn builder(clock: &FakeClock) -> mbr_auth_server::AuthorizationServerBuilder {
    AuthorizationServer::builder(
        Url::parse("https://svc.test").unwrap(),
        Url::parse(RESOURCE).unwrap(),
    )
    .default_scope("lore:read", "Read your lore")
    .scope("lore:write", "Change your lore")
    .includes(["lore:read"])
    .scope("admin", "Administer the service")
    .includes(["lore:write"])
    .consent(Page)
    .store(MemGrantStore::new())
    .clock(clock.clone())
    .random(FakeRandom::from_seed(7))
}

pub(crate) fn server(clock: &FakeClock) -> AuthorizationServer {
    builder(clock).finish().unwrap()
}

pub(crate) fn query(url: &Url, key: &str) -> Option<String> {
    url.query_pairs()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.into_owned())
}

pub(crate) struct Flow {
    pub client_id: String,
    pub verifier: Verifier,
}

pub(crate) async fn register(server: &AuthorizationServer) -> String {
    server
        .register(ClientRegistration::new([REDIRECT]).name("Test client"))
        .await
        .unwrap()
        .id
}

pub(crate) fn params(client_id: &str, verifier: &Verifier, scope: Option<&str>) -> AuthorizeParams {
    let mut p = AuthorizeParams::default();
    p.response_type = Some("code".into());
    p.client_id = Some(client_id.into());
    p.redirect_uri = Some(REDIRECT.into());
    p.scope = scope.map(Into::into);
    p.state = Some("st-1".into());
    p.code_challenge = Some(verifier.challenge().as_str().to_owned());
    p.code_challenge_method = Some("S256".into());
    p.resource = Some(RESOURCE.into());
    p
}

/// Authorize and return the pending request ID.
pub(crate) async fn pending(
    server: &AuthorizationServer,
    client_id: &str,
    verifier: &Verifier,
    scope: Option<&str>,
) -> String {
    match server.authorize(params(client_id, verifier, scope)).await {
        AuthorizeOutcome::Consent(url) => query(&url, "req").unwrap(),
        other => panic!("expected consent, got {other:?}"),
    }
}

/// Authorize, approve as `subject`, and return the code.
pub(crate) async fn code(
    server: &AuthorizationServer,
    flow: &Flow,
    subject: &str,
    scope: Option<&str>,
) -> SecretString {
    let req = pending(server, &flow.client_id, &flow.verifier, scope).await;
    let back = server
        .decide(&req, Decision::approve(subject))
        .await
        .unwrap();
    assert_eq!(query(&back, "state").as_deref(), Some("st-1"));
    assert_eq!(query(&back, "iss").as_deref(), Some("https://svc.test/"));
    SecretString::from(query(&back, "code").unwrap())
}

pub(crate) fn exchange(flow: &Flow, code: SecretString) -> CodeExchange {
    CodeExchange::new(
        code,
        flow.client_id.clone(),
        REDIRECT,
        SecretString::from(flow.verifier.expose().to_owned()),
    )
    .resource(RESOURCE)
}

/// A registered client that has been through the flow once.
pub(crate) async fn tokens(
    server: &AuthorizationServer,
    subject: &str,
    scope: Option<&str>,
) -> (Flow, TokenResponse) {
    let flow = Flow {
        client_id: register(server).await,
        verifier: Verifier::new(&FakeRandom::from_seed(11)),
    };
    let code = code(server, &flow, subject, scope).await;
    let tokens = server.exchange_code(exchange(&flow, code)).await.unwrap();
    (flow, tokens)
}

pub(crate) fn resource() -> Url {
    Url::parse(RESOURCE).unwrap()
}
