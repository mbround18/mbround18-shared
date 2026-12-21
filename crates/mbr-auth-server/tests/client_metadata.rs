#![allow(clippy::unwrap_used, clippy::expect_used)]
//! T023: client ID metadata documents, fetched from a local mock server through the test-only
//! `allow_private_client_metadata` hook (the default server refuses private addresses).

mod common;

use std::time::Duration;

use common::*;
use mbr_auth_core::pkce::Verifier;
use mbr_auth_server::{AuthorizationServer, AuthorizeOutcome, AuthzError};
use mbr_testkit::FakeClock;
use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const DOC: &str = "/oauth/client.json";

fn lenient(clock: &FakeClock) -> AuthorizationServer {
    builder(clock)
        .allow_private_client_metadata()
        .finish()
        .unwrap()
}

fn document(id: &str) -> serde_json::Value {
    json!({
        "client_id": id,
        "client_name": "Lore Desk",
        "redirect_uris": [REDIRECT],
        "token_endpoint_auth_method": "none",
    })
}

fn ok(body: serde_json::Value, max_age: u64) -> ResponseTemplate {
    ResponseTemplate::new(200)
        .insert_header("cache-control", format!("max-age={max_age}"))
        .set_body_json(body)
}

async fn authorize(authz: &AuthorizationServer, id: &str) -> AuthorizeOutcome {
    authz
        .authorize(params(
            id,
            &Verifier::new(&mbr_testkit::FakeRandom::from_seed(3)),
            None,
        ))
        .await
}

fn shown(outcome: AuthorizeOutcome) -> AuthzError {
    match outcome {
        AuthorizeOutcome::ShowError { error, .. } => error,
        other => panic!("expected an error page, got {other:?}"),
    }
}

#[tokio::test]
async fn good_document_names_the_client() {
    let mock = MockServer::start().await;
    let id = format!("{}{DOC}", mock.uri());
    Mock::given(method("GET"))
        .and(path(DOC))
        .respond_with(ok(document(&id), 600))
        .mount(&mock)
        .await;
    let clock = clock();
    let authz = lenient(&clock);
    let AuthorizeOutcome::Consent(url) = authorize(&authz, &id).await else {
        panic!("no consent")
    };
    let view = authz
        .consent_view(&query(&url, "req").unwrap(), None)
        .await
        .unwrap();
    assert_eq!(view.client_name, "Lore Desk");
    assert_eq!(view.client_id, id);
}

#[tokio::test]
async fn document_must_name_itself_and_fit() {
    let mock = MockServer::start().await;
    let id = format!("{}{DOC}", mock.uri());
    let clock = clock();
    let authz = lenient(&clock);
    for (body, why) in [
        (
            ok(document("https://elsewhere.test/client.json"), 600),
            "mismatched client_id",
        ),
        (
            ResponseTemplate::new(200).set_body_string("x".repeat(70 * 1024)),
            "oversize",
        ),
        (
            ResponseTemplate::new(302).insert_header("location", "https://evil.test/c.json"),
            "redirect",
        ),
        (
            ok(
                json!({ "client_id": id, "client_name": "x", "redirect_uris": ["http://evil.test/cb"] }),
                600,
            ),
            "bad redirect_uri",
        ),
    ] {
        mock.reset().await;
        Mock::given(method("GET"))
            .and(path(DOC))
            .respond_with(body)
            .mount(&mock)
            .await;
        let error = shown(authorize(&authz, &id).await);
        assert_eq!(error.body()["error"], "invalid_client", "{why}: {error}");
    }
}

#[tokio::test]
async fn private_addresses_are_refused_before_connecting() {
    let mock = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ok(json!({}), 600))
        .expect(0)
        .mount(&mock)
        .await;
    let clock = clock();
    let authz = server(&clock);
    let port = mock.address().port();
    for id in [
        format!("https://localhost:{port}{DOC}"),
        format!("https://127.0.0.1:{port}{DOC}"),
        format!("https://[::1]:{port}{DOC}"),
    ] {
        let error = shown(authorize(&authz, &id).await);
        assert!(
            matches!(error, AuthzError::Fetch(m) if m.contains("private")),
            "{id}"
        );
    }
    let error = shown(authorize(&authz, &format!("{}{DOC}", mock.uri())).await);
    assert_eq!(
        error.code(),
        "invalid_client",
        "plain http is not a document id"
    );
}

#[tokio::test]
async fn cached_then_stale_then_gone() {
    let mock = MockServer::start().await;
    let id = format!("{}{DOC}", mock.uri());
    Mock::given(method("GET"))
        .and(path(DOC))
        .respond_with(ok(document(&id), 600))
        .up_to_n_times(1)
        .expect(1)
        .mount(&mock)
        .await;
    Mock::given(method("GET"))
        .and(path(DOC))
        .respond_with(ResponseTemplate::new(503))
        .mount(&mock)
        .await;
    let clock = clock();
    let authz = lenient(&clock);
    assert!(matches!(
        authorize(&authz, &id).await,
        AuthorizeOutcome::Consent(_)
    ));
    clock.advance(Duration::from_secs(300));
    assert!(
        matches!(authorize(&authz, &id).await, AuthorizeOutcome::Consent(_)),
        "cache hit"
    );
    assert_eq!(mock.received_requests().await.unwrap().len(), 1);

    clock.advance(Duration::from_secs(600));
    assert!(
        matches!(authorize(&authz, &id).await, AuthorizeOutcome::Consent(_)),
        "stale reuse"
    );
    assert_eq!(
        mock.received_requests().await.unwrap().len(),
        2,
        "it did try again"
    );

    clock.advance(Duration::from_secs(3600));
    assert_eq!(
        shown(authorize(&authz, &id).await).body()["error"],
        "invalid_client",
        "past the hour"
    );
}
