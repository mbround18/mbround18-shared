//! The mock issuer behaves like an `IdP`: discovery, JWKS counting, authorize binding, token grants.
#![cfg(feature = "wiremock")]
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use mbr_auth_core::{PendingLogin, pkce};
use mbr_auth_testkit::conformance::provider::{codes, staged_fake};
use mbr_auth_testkit::{ClaimsBuilder, Clock, FakeClock, FakeRandom, wiremock_issuer};
use secrecy::ExposeSecret as _;
use serde_json::Value;
use url::Url;

fn clock() -> Arc<FakeClock> {
    Arc::new(FakeClock::new(
        UNIX_EPOCH + Duration::from_secs(1_700_000_000),
    ))
}

async fn get_json(url: &Url) -> (u16, Value) {
    let res = reqwest::get(url.clone()).await.unwrap();
    let status = res.status().as_u16();
    let body = res.text().await.unwrap();
    (status, serde_json::from_str(&body).unwrap_or(Value::Null))
}

async fn post_form(url: &Url, params: &[(&str, &str)]) -> (u16, Value) {
    let body = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(params)
        .finish();
    let res = reqwest::Client::new()
        .post(url.clone())
        .header("content-type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .unwrap();
    let status = res.status().as_u16();
    let body = res.text().await.unwrap();
    (status, serde_json::from_str(&body).unwrap_or(Value::Null))
}

fn payload(token: &str) -> Value {
    use base64::Engine as _;
    let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(token.split('.').nth(1).unwrap())
        .unwrap();
    serde_json::from_slice(&raw).unwrap()
}

#[tokio::test]
async fn discovery_points_at_the_mock() {
    let clock = clock();
    let fake = staged_fake(clock.clone() as Arc<dyn Clock>);
    let issuer = wiremock_issuer::start(&fake).await;
    let (status, doc) = get_json(&issuer.url("/.well-known/openid-configuration")).await;
    assert_eq!(status, 200);
    assert_eq!(doc["issuer"], issuer.issuer());
    assert_eq!(doc["jwks_uri"], issuer.url("jwks").as_str());
    assert!(doc["end_session_endpoint"].is_string());
    assert!(!issuer.issuer().ends_with('/'));
}

#[tokio::test]
async fn jwks_is_counted_and_can_fail() {
    let clock = clock();
    let fake = staged_fake(clock.clone() as Arc<dyn Clock>);
    let issuer = wiremock_issuer::start(&fake).await;
    let (status, doc) = get_json(&issuer.url("jwks")).await;
    assert_eq!(status, 200);
    assert_eq!(doc["keys"].as_array().unwrap().len(), 2);
    issuer.set_jwks_status(500);
    let (status, _) = get_json(&issuer.url("jwks")).await;
    assert_eq!(status, 500);
    assert_eq!(issuer.fetch_count(), 2);
    assert_eq!(fake.fetch_count(), 2);
}

#[tokio::test]
async fn token_endpoint_uses_the_known_pending_nonce_and_records_the_verifier() {
    let clock = clock();
    let fake = staged_fake(clock.clone() as Arc<dyn Clock>);
    let issuer = wiremock_issuer::start(&fake).await;
    let pending = PendingLogin::new(&FakeRandom::from_seed(3), clock.as_ref(), "/");
    let (status, body) = post_form(
        &issuer.url("token"),
        &[
            ("grant_type", "authorization_code"),
            ("code", codes::OK),
            ("redirect_uri", fake.redirect_uri().as_str()),
            ("code_verifier", pending.pkce_verifier.expose()),
            ("client_id", fake.client_id()),
        ],
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let id = payload(body["id_token"].as_str().unwrap());
    assert_eq!(id["nonce"], pending.nonce);
    assert_eq!(id["iss"], issuer.issuer());
    assert_eq!(id["sub"], "alice");
    assert_eq!(
        fake.last_code_verifier().as_deref(),
        Some(pending.pkce_verifier.expose())
    );
    let last = issuer.last_token_request().unwrap();
    assert_eq!(last.grant_type, "authorization_code");
    assert_eq!(last.client_id.as_deref(), Some(fake.client_id()));
    assert!(!last.has_secret);

    // The refresh token it handed out refreshes to the same subject.
    let refresh = body["refresh_token"].as_str().unwrap();
    let (status, body) = post_form(
        &issuer.url("token"),
        &[("grant_type", "refresh_token"), ("refresh_token", refresh)],
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(payload(body["id_token"].as_str().unwrap())["sub"], "alice");
}

#[tokio::test]
async fn staged_errors_map_to_oauth_errors() {
    let clock = clock();
    let fake = staged_fake(clock.clone() as Arc<dyn Clock>);
    let issuer = wiremock_issuer::start(&fake).await;
    let (status, body) = post_form(
        &issuer.url("token"),
        &[
            ("grant_type", "authorization_code"),
            ("code", codes::REJECTED),
        ],
    )
    .await;
    assert_eq!(
        (status, body["error"].as_str()),
        (400, Some("invalid_grant"))
    );
    let (status, _) = post_form(
        &issuer.url("token"),
        &[
            ("grant_type", "authorization_code"),
            ("code", codes::TRANSIENT),
        ],
    )
    .await;
    assert_eq!(status, 503);
    let (status, body) = post_form(
        &issuer.url("token"),
        &[("grant_type", "authorization_code"), ("code", "nope")],
    )
    .await;
    assert_eq!(
        (status, body["error"].as_str()),
        (400, Some("invalid_grant"))
    );
    let (status, body) = post_form(
        &issuer.url("token"),
        &[
            ("grant_type", "authorization_code"),
            ("code", codes::OK),
            ("client_id", "someone-else"),
        ],
    )
    .await;
    assert_eq!(
        (status, body["error"].as_str()),
        (401, Some("invalid_client"))
    );
}

#[tokio::test]
async fn authorize_binds_nonce_and_checks_the_verifier() {
    let clock = clock();
    let fake = staged_fake(clock.clone() as Arc<dyn Clock>);
    let issuer = wiremock_issuer::start(&fake).await;
    issuer.next_login(
        ClaimsBuilder::new("carol")
            .roles("roles", ["member"])
            .build(),
    );
    let verifier =
        pkce::Verifier::from_raw("a-very-long-and-random-code-verifier-value-1234567890");
    let mut authorize = issuer.url("authorize");
    authorize
        .query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", fake.client_id())
        .append_pair("redirect_uri", fake.redirect_uri().as_str())
        .append_pair("state", "st-1")
        .append_pair("nonce", "nonce-1")
        .append_pair("code_challenge", verifier.challenge().as_str())
        .append_pair("code_challenge_method", "S256");

    // Over HTTP: a 302 back to the client.
    let res = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
        .get(authorize.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(res.status().as_u16(), 302);
    let back = Url::parse(res.headers()["location"].to_str().unwrap()).unwrap();
    assert_eq!(back.origin(), fake.redirect_uri().origin());
    let code = back
        .query_pairs()
        .find(|(k, _)| k == "code")
        .map(|(_, v)| v.into_owned())
        .unwrap();
    assert!(back.query().unwrap().contains("state=st-1"));

    // Wrong verifier → invalid_grant; right verifier → token with the bound nonce.
    let (status, _) = post_form(
        &issuer.url("token"),
        &[
            ("grant_type", "authorization_code"),
            ("code", &code),
            (
                "code_verifier",
                "not-the-verifier-that-was-bound-to-this-code-0000",
            ),
        ],
    )
    .await;
    assert_eq!(status, 400);
    let (status, body) = post_form(
        &issuer.url("token"),
        &[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("code_verifier", verifier.expose()),
        ],
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let id = payload(body["id_token"].as_str().unwrap());
    assert_eq!(id["nonce"], "nonce-1");
    assert_eq!(id["sub"], "carol");

    // In-process authorize does the same thing without the HTTP hop.
    let back = issuer.authorize(&authorize);
    assert!(back.query().unwrap().contains("code=code-login-2"));
}

#[tokio::test]
async fn userinfo_echoes_the_bearer_claims_and_logout_redirects() {
    let clock = clock();
    let fake = staged_fake(clock.clone() as Arc<dyn Clock>);
    let issuer = wiremock_issuer::start(&fake).await;
    let token = fake.access_token(ClaimsBuilder::new("alice").email("a@b.c").build());
    let res = reqwest::Client::new()
        .get(issuer.url("userinfo"))
        .bearer_auth(token.expose_secret())
        .send()
        .await
        .unwrap();
    assert_eq!(res.status().as_u16(), 200);
    let body: Value = serde_json::from_str(&res.text().await.unwrap()).unwrap();
    assert_eq!(body["email"], "a@b.c");

    let res = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
        .get(issuer.url("logout?post_logout_redirect_uri=https://app.test/bye"))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status().as_u16(), 302);
    assert_eq!(res.headers()["location"], "https://app.test/bye");
}
