#![allow(clippy::unwrap_used, clippy::expect_used)]
//! T046 (SC-007): no token, code, verifier, `state` or challenge value reaches a span or event,
//! on the happy path or any failure path.

mod common;

use common::*;
use mbr_auth_core::pkce::Verifier;
use mbr_auth_server::{AuthorizeOutcome, Decision, RefreshRequest};
use mbr_auth_testkit::capture_spans;
use mbr_testkit::FakeRandom;
use secrecy::{ExposeSecret, SecretString};

const STATE: &str = "state-5ecret-7d1c";

#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "one flow through every path, read top to bottom"
)]
async fn telemetry_never_carries_secrets() {
    let capture = capture_spans();
    let clock = clock();
    let authz = server(&clock);
    let client_id = register(&authz).await;
    let verifier = Verifier::new(&FakeRandom::from_seed(29));
    let challenge = verifier.challenge().as_str().to_owned();
    let mut secrets = vec![
        STATE.to_owned(),
        verifier.expose().to_owned(),
        challenge.clone(),
    ];

    let mut p = params(&client_id, &verifier, Some("lore:write"));
    p.state = Some(STATE.into());
    let AuthorizeOutcome::Consent(url) = authz.authorize(p).await else {
        panic!("no consent")
    };
    let back = authz
        .decide(&query(&url, "req").unwrap(), Decision::approve("alice"))
        .await
        .unwrap();
    let code = query(&back, "code").unwrap();
    secrets.push(code.clone());

    let flow = Flow {
        client_id: client_id.clone(),
        verifier,
    };
    let wrong = mbr_auth_server::CodeExchange::new(
        SecretString::from(code.clone()),
        client_id.clone(),
        REDIRECT,
        SecretString::from("wrong-verifier-5ecret-0000000000000000000000000".to_owned()),
    );
    secrets.push("wrong-verifier-5ecret-0000000000000000000000000".into());
    assert!(authz.exchange_code(wrong).await.is_err(), "bad verifier");

    let mut p = params(&client_id, &flow.verifier, Some("lore:write"));
    p.state = Some(STATE.into());
    let AuthorizeOutcome::Consent(url) = authz.authorize(p).await else {
        panic!("no consent")
    };
    let back = authz
        .decide(&query(&url, "req").unwrap(), Decision::approve("alice"))
        .await
        .unwrap();
    let code = query(&back, "code").unwrap();
    secrets.push(code.clone());
    let first = authz
        .exchange_code(exchange(&flow, SecretString::from(code.clone())))
        .await
        .unwrap();
    assert!(
        authz
            .exchange_code(exchange(&flow, SecretString::from(code)))
            .await
            .is_err(),
        "code reuse"
    );

    let (bob, t) = tokens(&authz, "bob", None).await;
    secrets.push(t.access_token.expose_secret().to_owned());
    secrets.push(t.refresh_token.expose_secret().to_owned());
    authz.verify(&t.access_token, &resource()).await.unwrap();
    authz.verify(&t.access_token, &resource()).await.unwrap();
    let rotated = authz
        .refresh(RefreshRequest::new(
            SecretString::from(t.refresh_token.expose_secret().to_owned()),
            bob.client_id.clone(),
        ))
        .await;
    let r = rotated.expect("rotation");
    secrets.push(r.access_token.expose_secret().to_owned());
    secrets.push(r.refresh_token.expose_secret().to_owned());
    let reuse = RefreshRequest::new(
        SecretString::from(t.refresh_token.expose_secret().to_owned()),
        bob.client_id.clone(),
    );
    assert!(authz.refresh(reuse).await.is_err(), "refresh reuse");

    for bogus in [
        "mat_bogus5ecretAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        "not-a-token-5ecret",
    ] {
        secrets.push(bogus.into());
        assert!(
            authz
                .verify(&SecretString::from(bogus.to_owned()), &resource())
                .await
                .is_err()
        );
    }
    secrets.push(first.access_token.expose_secret().to_owned());
    authz.revoke_token(&first.refresh_token).await.unwrap();
    secrets.push(first.refresh_token.expose_secret().to_owned());
    assert!(
        authz
            .verify(&first.access_token, &resource())
            .await
            .is_err(),
        "revoked"
    );

    assert!(
        !capture.spans_named("authz.token").is_empty(),
        "the capture is live"
    );
    assert_ne!(
        capture.spans_named("authz.verify"),
        [] as [mbr_auth_testkit::Captured; 0]
    );
    for s in &secrets {
        capture.assert_absent(s);
    }
}
