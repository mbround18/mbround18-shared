//! T069: signature vectors, prefix handling, malformed headers and delivery ids.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::SystemTime;

use http::{HeaderMap, HeaderName, HeaderValue};
use mbr_auth_webhooks::{Scheme, Secrets, WebhookError, delivery_id, verify};
use secrecy::SecretString;

/// GitHub's documented example (docs: "Validating webhook deliveries").
const SECRET: &str = "It's a Secret to Everybody";
const BODY: &[u8] = b"Hello, World!";
const HEX: &str = "757107ea0eb2509fc211221cce984b8a37570b6d7586c22c46f4379c8b043e17";

fn secrets() -> Secrets {
    Secrets::new(SecretString::from(SECRET))
}

fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
    let mut h = HeaderMap::new();
    for (k, v) in pairs {
        h.insert(
            HeaderName::from_bytes(k.as_bytes()).unwrap(),
            HeaderValue::from_str(v).unwrap(),
        );
    }
    h
}

fn now() -> SystemTime {
    SystemTime::now()
}

#[test]
fn github_published_vector_verifies() {
    let h = headers(&[("x-hub-signature-256", &format!("sha256={HEX}"))]);
    verify(&Scheme::GitHubSha256, &h, BODY, &secrets(), now()).expect("vector");
}

#[test]
fn uppercase_hex_is_accepted() {
    let h = headers(&[(
        "x-hub-signature-256",
        &format!("sha256={}", HEX.to_uppercase()),
    )]);
    verify(&Scheme::GitHubSha256, &h, BODY, &secrets(), now()).expect("case-insensitive hex");
}

#[test]
fn one_byte_body_change_is_a_mismatch() {
    let h = headers(&[("x-hub-signature-256", &format!("sha256={HEX}"))]);
    let err = verify(
        &Scheme::GitHubSha256,
        &h,
        b"Hello, World?",
        &secrets(),
        now(),
    )
    .unwrap_err();
    assert!(matches!(err, WebhookError::SignatureMismatch), "{err:?}");
    assert_eq!(err.code(), "signature_mismatch");
}

#[test]
fn one_nibble_signature_change_is_a_mismatch() {
    let mut tampered = HEX.to_owned();
    tampered.replace_range(0..1, "8");
    let h = headers(&[("x-hub-signature-256", &format!("sha256={tampered}"))]);
    let err = verify(&Scheme::GitHubSha256, &h, BODY, &secrets(), now()).unwrap_err();
    assert!(matches!(err, WebhookError::SignatureMismatch), "{err:?}");
}

#[test]
fn wrong_secret_is_a_mismatch() {
    let h = headers(&[("x-hub-signature-256", &format!("sha256={HEX}"))]);
    let other = Secrets::new(SecretString::from("not the secret"));
    let err = verify(&Scheme::GitHubSha256, &h, BODY, &other, now()).unwrap_err();
    assert!(matches!(err, WebhookError::SignatureMismatch), "{err:?}");
}

#[test]
fn missing_header_is_missing_signature() {
    let h = headers(&[("x-github-delivery", "abc")]);
    let err = verify(&Scheme::GitHubSha256, &h, BODY, &secrets(), now()).unwrap_err();
    assert!(matches!(err, WebhookError::MissingSignature), "{err:?}");
    assert_eq!(err.code(), "missing_signature");
}

#[test]
fn malformed_signatures_are_rejected_before_any_hmac() {
    for bad in [
        format!("sha1={HEX}"),
        HEX[..62].to_owned(),
        format!("{HEX}00"),
        format!("sha256={}zz", &HEX[..62]),
        String::new(),
        "sha256=".to_owned(),
    ] {
        let h = headers(&[("x-hub-signature-256", &bad)]);
        let err = verify(&Scheme::GitHubSha256, &h, BODY, &secrets(), now()).unwrap_err();
        assert!(
            matches!(err, WebhookError::MalformedSignature),
            "{bad:?} → {err:?}"
        );
        assert_eq!(err.code(), "malformed_signature");
    }
}

#[test]
fn forgejo_and_gitea_headers_are_bare_hex() {
    for name in ["x-forgejo-signature", "x-gitea-signature"] {
        let h = headers(&[(name, HEX)]);
        verify(&Scheme::ForgejoGitea, &h, BODY, &secrets(), now()).expect(name);
    }
    let h = headers(&[("x-hub-signature-256", &format!("sha256={HEX}"))]);
    assert!(matches!(
        verify(&Scheme::ForgejoGitea, &h, BODY, &secrets(), now()),
        Err(WebhookError::MissingSignature)
    ));
}

#[test]
fn generic_header_accepts_bare_or_prefixed_hex() {
    let scheme = Scheme::generic();
    for value in [HEX.to_owned(), format!("sha256={HEX}")] {
        let h = headers(&[("x-mbr-signature", &value)]);
        verify(&scheme, &h, BODY, &secrets(), now()).expect("generic");
    }
    let custom = Scheme::GenericHeader(HeaderName::from_static("x-keel-signature"));
    let h = headers(&[("x-keel-signature", HEX)]);
    verify(&custom, &h, BODY, &secrets(), now()).expect("custom header");
}

#[test]
fn delivery_ids_follow_the_scheme() {
    let h = headers(&[
        ("x-github-delivery", "72d3162e-cc78-11e3-81ab-4c9367dc0958"),
        ("x-forgejo-delivery", "f1"),
        ("x-mbr-delivery", " m1 "),
        ("x-keel-delivery", "k1"),
    ]);
    assert_eq!(
        delivery_id(&Scheme::GitHubSha256, &h),
        Some("72d3162e-cc78-11e3-81ab-4c9367dc0958")
    );
    assert_eq!(delivery_id(&Scheme::ForgejoGitea, &h), Some("f1"));
    assert_eq!(delivery_id(&Scheme::generic(), &h), Some("m1"), "trimmed");
    let keel = Scheme::GenericHeader(HeaderName::from_static("x-keel-signature"));
    assert_eq!(delivery_id(&keel, &h), Some("k1"));
    let odd = Scheme::GenericHeader(HeaderName::from_static("x-sig"));
    assert_eq!(delivery_id(&odd, &h), None, "no -signature suffix → no id");

    let gitea = headers(&[("x-gitea-delivery", "g1")]);
    assert_eq!(delivery_id(&Scheme::ForgejoGitea, &gitea), Some("g1"));
    let empty = headers(&[("x-github-delivery", "  ")]);
    assert_eq!(delivery_id(&Scheme::GitHubSha256, &empty), None);
}

#[test]
fn secrets_debug_is_redacted() {
    let s = secrets().with_previous(SecretString::from("old"), now());
    let dbg = format!("{s:?}");
    assert!(!dbg.contains(SECRET) && !dbg.contains("old"), "{dbg}");
    assert!(dbg.contains("<redacted>"));
}
