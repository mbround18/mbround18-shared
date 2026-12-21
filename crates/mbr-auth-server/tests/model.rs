#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Field limits from data-model.md.

use mbr_auth_server::model::{
    check_challenge, check_client_name, check_extra, check_state, check_subject,
};
use mbr_auth_server::scopes::valid_id;

#[test]
fn client_name_is_1_to_100_characters() {
    assert!(check_client_name("").is_err());
    assert!(check_client_name("a").is_ok());
    assert!(
        check_client_name(&"é".repeat(100)).is_ok(),
        "characters, not bytes"
    );
    assert!(check_client_name(&"a".repeat(101)).is_err());
}

#[test]
fn state_is_at_most_1024_characters() {
    assert!(check_state(&"s".repeat(1024)).is_ok());
    assert!(check_state(&"s".repeat(1025)).is_err());
}

#[test]
fn subject_is_1_to_255_characters() {
    assert!(check_subject("").is_err());
    assert!(check_subject(&"u".repeat(255)).is_ok());
    assert!(check_subject(&"u".repeat(256)).is_err());
}

#[test]
fn extra_is_at_most_16_kib_serialised() {
    assert!(check_extra(&serde_json::json!("x".repeat(16 * 1024 - 2))).is_ok());
    assert!(check_extra(&serde_json::json!("x".repeat(16 * 1024))).is_err());
}

#[test]
fn scope_ids_are_1_to_64_of_the_allowed_characters() {
    assert!(valid_id("lore:read"));
    assert!(valid_id("a.b_c-d:9"));
    assert!(!valid_id(""));
    assert!(!valid_id(&"a".repeat(65)));
    assert!(!valid_id("Lore"));
    assert!(!valid_id("lore read"));
}

#[test]
fn challenge_is_43_base64url_characters() {
    assert!(check_challenge("E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM").is_ok());
    assert!(check_challenge("E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-c").is_err());
    assert!(check_challenge("E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw+cM").is_err());
}

#[tokio::test]
async fn redirect_uris_are_1_to_10() {
    use mbr_auth_server::{AuthorizationServer, ClientRegistration, Consent, ConsentRequest};
    struct Page;
    impl Consent for Page {
        fn start(&self, _: &ConsentRequest) -> url::Url {
            url::Url::parse("https://svc.test/consent").unwrap()
        }
    }
    let server = AuthorizationServer::builder(
        url::Url::parse("https://svc.test").unwrap(),
        url::Url::parse("https://svc.test/mcp").unwrap(),
    )
    .default_scope("a", "A")
    .consent(Page)
    .store(mbr_auth_server::MemGrantStore::new())
    .finish()
    .unwrap();
    let ten: Vec<String> = (0..10).map(|i| format!("https://app.test/cb{i}")).collect();
    assert!(
        server
            .register(ClientRegistration::new(ten.clone()))
            .await
            .is_ok()
    );
    let mut eleven = ten;
    eleven.push("https://app.test/cb10".into());
    assert!(
        server
            .register(ClientRegistration::new(eleven))
            .await
            .is_err()
    );
}
