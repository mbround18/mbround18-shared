//! `OriginLockedClient`: host lock, no redirects, size cap, status mapping.
#![allow(clippy::unwrap_used)]

use mbr_auth_oidc::{HttpError, MAX_BODY_BYTES, OriginLockedClient};
use secrecy::SecretString;
use url::Url;
use wiremock::matchers::{body_string_contains, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn url(server: &MockServer, path: &str) -> Url {
    Url::parse(&format!("{}{path}", server.uri())).unwrap()
}

#[tokio::test]
async fn refuses_other_origins_before_connecting() {
    let issuer = MockServer::start().await;
    let other = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/jwks"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"keys": []})))
        .expect(0)
        .mount(&other)
        .await;
    let client = OriginLockedClient::new(&Url::parse(&issuer.uri()).unwrap(), None, true).unwrap();
    assert!(client.is_locked());
    let err = client
        .get_json(&url(&other, "/jwks?x=secret"))
        .await
        .unwrap_err();
    match err {
        HttpError::OriginMismatch { url, .. } => assert!(!url.contains("secret"), "{url}"),
        other => panic!("{other:?}"),
    }
    let https = Url::parse(&format!("https://{}/jwks", issuer.address())).unwrap();
    assert!(matches!(
        client.get_json(&https).await.unwrap_err(),
        HttpError::OriginMismatch { .. }
    ));
    // Unlocked: the request goes out.
    let open = OriginLockedClient::new(&Url::parse(&issuer.uri()).unwrap(), None, false).unwrap();
    assert!(!open.is_locked());
    let res = open.get_json(&url(&other, "/missing")).await.unwrap_err();
    assert!(
        matches!(res, HttpError::Status { status: 404, .. }),
        "{res:?}"
    );
}

#[tokio::test]
async fn never_follows_redirects_and_maps_statuses() {
    let issuer = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/redirect"))
        .respond_with(ResponseTemplate::new(302).insert_header("location", "/elsewhere"))
        .mount(&issuer)
        .await;
    Mock::given(method("GET"))
        .and(path("/elsewhere"))
        .respond_with(ResponseTemplate::new(200).set_body_string("{}"))
        .expect(0)
        .mount(&issuer)
        .await;
    Mock::given(method("GET"))
        .and(path("/down"))
        .respond_with(
            ResponseTemplate::new(503)
                .set_body_json(serde_json::json!({"error": "temporarily_unavailable"})),
        )
        .mount(&issuer)
        .await;
    Mock::given(method("GET"))
        .and(path("/text"))
        .respond_with(ResponseTemplate::new(200).set_body_string("not json"))
        .mount(&issuer)
        .await;
    let client = OriginLockedClient::new(&Url::parse(&issuer.uri()).unwrap(), None, true).unwrap();
    assert!(matches!(
        client
            .get_json(&url(&issuer, "/redirect"))
            .await
            .unwrap_err(),
        HttpError::Status { status: 302, .. }
    ));
    let down = client.get_json(&url(&issuer, "/down")).await.unwrap_err();
    assert!(matches!(down, HttpError::Status { status: 503, .. }));
    assert_eq!(
        down.oauth_error().as_deref(),
        Some("temporarily_unavailable")
    );
    assert!(matches!(
        client.get_json(&url(&issuer, "/text")).await.unwrap_err(),
        HttpError::Json(_)
    ));
}

#[tokio::test]
async fn caps_the_body() {
    let issuer = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/big"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![b' '; MAX_BODY_BYTES + 1]))
        .mount(&issuer)
        .await;
    Mock::given(method("GET"))
        .and(path("/fits"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![b' '; MAX_BODY_BYTES]))
        .mount(&issuer)
        .await;
    let client = OriginLockedClient::new(&Url::parse(&issuer.uri()).unwrap(), None, true).unwrap();
    assert!(matches!(
        client.get(&url(&issuer, "/big"), None).await.unwrap_err(),
        HttpError::TooLarge
    ));
    assert_eq!(
        client
            .get(&url(&issuer, "/fits"), None)
            .await
            .unwrap()
            .len(),
        MAX_BODY_BYTES
    );
}

#[tokio::test]
async fn post_form_sends_basic_credentials_and_form_body() {
    let issuer = MockServer::start().await;
    // "test-client:s3cret" in base64.
    Mock::given(method("POST"))
        .and(path("/token"))
        .and(header("authorization", "Basic dGVzdC1jbGllbnQ6czNjcmV0"))
        .and(header("content-type", "application/x-www-form-urlencoded"))
        .and(body_string_contains("grant_type=authorization_code"))
        .and(body_string_contains("code=a+b%26c"))
        .respond_with(ResponseTemplate::new(200).set_body_string("{\"ok\":true}"))
        .mount(&issuer)
        .await;
    let client = OriginLockedClient::new(&Url::parse(&issuer.uri()).unwrap(), None, true).unwrap();
    let secret = SecretString::from("s3cret");
    let body = client
        .post_form(
            &url(&issuer, "/token"),
            &[("grant_type", "authorization_code"), ("code", "a b&c")],
            Some(("test-client", &secret)),
        )
        .await
        .unwrap();
    assert_eq!(body, b"{\"ok\":true}");
}

#[tokio::test]
async fn bad_ca_file_is_a_config_error() {
    let dir = std::env::temp_dir().join(format!("mbr-auth-oidc-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("ca.pem");
    std::fs::write(&path, b"not a certificate").unwrap();
    let issuer = Url::parse("https://idp.test").unwrap();
    let err = OriginLockedClient::new(&issuer, Some(&path), true).unwrap_err();
    assert_eq!(err.code(), "invalid_config");
    let missing = OriginLockedClient::new(&issuer, Some(&dir.join("nope.pem")), true).unwrap_err();
    assert!(missing.to_string().contains("nope.pem"), "{missing}");
    std::fs::remove_dir_all(&dir).unwrap();
}
