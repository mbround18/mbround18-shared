//! T069: the previous secret is accepted only inside its window.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::{Duration, SystemTime};

use hmac::{Hmac, Mac as _};
use http::{HeaderMap, HeaderValue};
use mbr_auth_webhooks::{Scheme, Secrets, WebhookError, verify};
use secrecy::SecretString;
use sha2::Sha256;

const BODY: &[u8] = b"{\"ref\":\"refs/heads/main\"}";

fn signed(secret: &str) -> HeaderMap {
    let mut mac =
        <Hmac<Sha256> as hmac::digest::KeyInit>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(BODY);
    let hex = mac
        .finalize()
        .into_bytes()
        .iter()
        .fold(String::new(), |mut acc, b| {
            use std::fmt::Write as _;
            let _ = write!(acc, "{b:02x}");
            acc
        });
    let mut h = HeaderMap::new();
    h.insert(
        "x-hub-signature-256",
        HeaderValue::from_str(&format!("sha256={hex}")).unwrap(),
    );
    h
}

#[test]
fn previous_secret_is_accepted_inside_the_window_only() {
    let rotated_at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let window = Duration::from_hours(1);
    let secrets = Secrets::new(SecretString::from("new"))
        .with_previous(SecretString::from("old"), rotated_at + window);

    // Inside the window both verify.
    let inside = rotated_at + Duration::from_mins(59);
    verify(
        &Scheme::GitHubSha256,
        &signed("new"),
        BODY,
        &secrets,
        inside,
    )
    .expect("current");
    verify(
        &Scheme::GitHubSha256,
        &signed("old"),
        BODY,
        &secrets,
        inside,
    )
    .expect("previous");

    // At and after `valid_until` only the current secret does.
    for after in [
        rotated_at + window,
        rotated_at + window + Duration::from_secs(1),
    ] {
        verify(&Scheme::GitHubSha256, &signed("new"), BODY, &secrets, after).expect("current");
        let err = verify(&Scheme::GitHubSha256, &signed("old"), BODY, &secrets, after).unwrap_err();
        assert!(matches!(err, WebhookError::SignatureMismatch), "{err:?}");
    }
    assert!(secrets.previous_at(inside).is_some());
    assert!(secrets.previous_at(rotated_at + window).is_none());
}

#[test]
fn without_a_previous_secret_only_the_current_one_is_tried() {
    let secrets = Secrets::new(SecretString::from("new"));
    let now = SystemTime::now();
    verify(&Scheme::GitHubSha256, &signed("new"), BODY, &secrets, now).expect("current");
    let err = verify(&Scheme::GitHubSha256, &signed("old"), BODY, &secrets, now).unwrap_err();
    assert!(matches!(err, WebhookError::SignatureMismatch), "{err:?}");
}

#[test]
fn a_third_secret_never_verifies() {
    let secrets = Secrets::new(SecretString::from("new")).with_previous(
        SecretString::from("old"),
        SystemTime::now() + Duration::from_hours(1),
    );
    let err = verify(
        &Scheme::GitHubSha256,
        &signed("older"),
        BODY,
        &secrets,
        SystemTime::now(),
    )
    .unwrap_err();
    assert!(matches!(err, WebhookError::SignatureMismatch), "{err:?}");
}
