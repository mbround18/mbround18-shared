#![allow(clippy::unwrap_used, clippy::expect_used)]
//! User story 2: stolen or replayed tokens and codes stop working.

mod common;

use std::time::Duration;

use common::*;
use mbr_auth_server::{AuthzError, CodeExchange, EndReason, RefreshRequest};
use secrecy::{ExposeSecret, SecretString};

#[tokio::test]
async fn code_reuse_ends_the_grant() {
    let clock = clock();
    let server = server(&clock);
    let flow = Flow {
        client_id: common::register(&server).await,
        verifier: mbr_auth_core::pkce::Verifier::new(&mbr_testkit::FakeRandom::from_seed(5)),
    };
    let code = code(&server, &flow, "alice", None).await;
    let tokens = server
        .exchange_code(exchange(&flow, code.clone()))
        .await
        .unwrap();
    let again = server.exchange_code(exchange(&flow, code)).await;
    assert!(matches!(again, Err(AuthzError::InvalidGrant(_))));
    clock.advance(Duration::from_secs(3));
    assert!(matches!(
        server.verify(&tokens.access_token, &resource()).await,
        Err(AuthzError::InvalidToken)
    ));
    assert_eq!(
        server.grants_for("alice").await.unwrap(),
        [] as [mbr_auth_server::GrantSummary; 0]
    );
}

#[tokio::test]
async fn refresh_reuse_ends_the_grant() {
    let clock = clock();
    let server = server(&clock);
    let (flow, first) = tokens(&server, "alice", None).await;
    let second = server
        .refresh(RefreshRequest::new(
            first.refresh_token.clone(),
            flow.client_id.clone(),
        ))
        .await
        .unwrap();
    let replay = server
        .refresh(RefreshRequest::new(
            first.refresh_token.clone(),
            flow.client_id.clone(),
        ))
        .await;
    assert!(matches!(replay, Err(AuthzError::InvalidGrant(_))));
    let next = server
        .refresh(RefreshRequest::new(
            second.refresh_token.clone(),
            flow.client_id.clone(),
        ))
        .await;
    assert!(next.is_err(), "the whole grant ended, the newest token too");
    assert!(
        server
            .verify(&second.access_token, &resource())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn concurrent_refreshes_have_one_winner_and_end_the_grant() {
    let clock = clock();
    let server = server(&clock);
    let (flow, first) = tokens(&server, "alice", None).await;
    let a = server.refresh(RefreshRequest::new(
        first.refresh_token.clone(),
        flow.client_id.clone(),
    ));
    let b = server.refresh(RefreshRequest::new(
        first.refresh_token.clone(),
        flow.client_id.clone(),
    ));
    let (a, b) = tokio::join!(a, b);
    assert_eq!([a.is_ok(), b.is_ok()].iter().filter(|ok| **ok).count(), 1);
    assert!(
        server.grants_for("alice").await.unwrap().is_empty(),
        "strict: the loser ends it"
    );
}

#[tokio::test]
async fn pkce_redirect_and_client_must_match() {
    let clock = clock();
    let server = server(&clock);
    let flow = Flow {
        client_id: common::register(&server).await,
        verifier: mbr_auth_core::pkce::Verifier::new(&mbr_testkit::FakeRandom::from_seed(5)),
    };
    let wrong_verifier = |code: SecretString| {
        CodeExchange::new(
            code,
            flow.client_id.clone(),
            REDIRECT,
            SecretString::from("x".repeat(43)),
        )
    };
    let wrong_redirect = |code: SecretString| {
        CodeExchange::new(
            code,
            flow.client_id.clone(),
            "http://localhost:5555/other",
            SecretString::from(flow.verifier.expose().to_owned()),
        )
    };
    let wrong_client = |code: SecretString| {
        CodeExchange::new(
            code,
            "someone-else",
            REDIRECT,
            SecretString::from(flow.verifier.expose().to_owned()),
        )
    };
    let wrong_resource =
        |code: SecretString| exchange(&flow, code).resource("https://other.test/mcp");
    for make in [
        &wrong_verifier as &dyn Fn(SecretString) -> CodeExchange,
        &wrong_redirect,
        &wrong_client,
        &wrong_resource,
    ] {
        let code = code(&server, &flow, "alice", None).await;
        let result = server.exchange_code(make(code.clone())).await;
        assert!(result.is_err(), "mismatch refused");
        assert!(
            server.exchange_code(exchange(&flow, code)).await.is_err(),
            "a refused code is still used up"
        );
    }
}

#[tokio::test]
async fn codes_expire() {
    let clock = clock();
    let server = server(&clock);
    let flow = Flow {
        client_id: common::register(&server).await,
        verifier: mbr_auth_core::pkce::Verifier::new(&mbr_testkit::FakeRandom::from_seed(5)),
    };
    let code = code(&server, &flow, "alice", None).await;
    clock.advance(Duration::from_secs(61));
    assert!(matches!(
        server.exchange_code(exchange(&flow, code)).await,
        Err(AuthzError::InvalidGrant(_))
    ));
}

#[tokio::test]
async fn tokens_are_bound_to_their_resource_and_expire() {
    let clock = clock();
    let server = builder(&clock)
        .resource(url::Url::parse("https://svc.test/other").unwrap())
        .finish()
        .unwrap();
    let (_, tokens) = tokens(&server, "alice", None).await;
    let other = url::Url::parse("https://svc.test/other").unwrap();
    assert!(server.verify(&tokens.access_token, &other).await.is_err());
    assert!(
        server
            .verify(&tokens.access_token, &resource())
            .await
            .is_ok()
    );
    clock.advance(Duration::from_secs(3601));
    assert!(
        server
            .verify(&tokens.access_token, &resource())
            .await
            .is_err()
    );
    assert!(
        server
            .verify(&SecretString::from("mat_nope"), &resource())
            .await
            .is_err()
    );
    assert!(
        server
            .verify(&tokens.refresh_token, &resource())
            .await
            .is_err(),
        "a refresh token is not a bearer token"
    );
}

#[tokio::test]
async fn idle_grants_end() {
    let clock = clock();
    let server = server(&clock);
    let (flow, tokens) = tokens(&server, "alice", None).await;
    clock.advance(Duration::from_hours(2184));
    let refresh = server
        .refresh(RefreshRequest::new(
            tokens.refresh_token.clone(),
            flow.client_id.clone(),
        ))
        .await;
    assert!(matches!(refresh, Err(AuthzError::InvalidGrant(_))));
}

#[tokio::test]
async fn refresh_narrows_never_widens() {
    let clock = clock();
    let server = server(&clock);
    let (flow, first) = tokens(&server, "alice", Some("lore:read lore:write")).await;
    let wider = server
        .refresh(
            RefreshRequest::new(first.refresh_token.clone(), flow.client_id.clone()).scope("admin"),
        )
        .await;
    assert!(matches!(wider, Err(AuthzError::InvalidScope(_))));
    let narrow = server
        .refresh(
            RefreshRequest::new(first.refresh_token.clone(), flow.client_id.clone())
                .scope("lore:read"),
        )
        .await
        .unwrap();
    assert_eq!(narrow.scope.to_string(), "lore:read");
    let after = server
        .refresh(
            RefreshRequest::new(narrow.refresh_token.clone(), flow.client_id.clone())
                .scope("lore:write"),
        )
        .await;
    assert!(after.is_err(), "the grant itself narrowed");
}

#[tokio::test]
async fn refresh_by_another_client_is_refused_without_rotating() {
    let clock = clock();
    let server = server(&clock);
    let (flow, first) = tokens(&server, "alice", None).await;
    let other = server
        .refresh(RefreshRequest::new(
            first.refresh_token.clone(),
            "someone-else",
        ))
        .await;
    assert!(other.is_err());
    assert!(
        server
            .refresh(RefreshRequest::new(
                first.refresh_token.clone(),
                flow.client_id.clone()
            ))
            .await
            .is_ok(),
        "the rightful client can still refresh"
    );
}

#[tokio::test]
async fn revocation_is_immediate_in_this_process() {
    let clock = clock();
    let server = server(&clock);
    let (_, tokens) = tokens(&server, "alice", None).await;
    let who = server
        .verify(&tokens.access_token, &resource())
        .await
        .unwrap();
    server.revoke_grant(&who.grant_id).await.unwrap();
    assert!(
        server
            .verify(&tokens.access_token, &resource())
            .await
            .is_err(),
        "no cached pass"
    );
    server
        .revoke_token(&SecretString::from("mat_unknown"))
        .await
        .unwrap();
}

#[tokio::test]
async fn client_revocation_ends_the_grant() {
    let clock = clock();
    let server = server(&clock);
    let (flow, tokens) = tokens(&server, "alice", None).await;
    server.revoke_token(&tokens.refresh_token).await.unwrap();
    assert!(
        server
            .verify(&tokens.access_token, &resource())
            .await
            .is_err()
    );
    assert!(
        server
            .refresh(RefreshRequest::new(
                tokens.refresh_token.clone(),
                flow.client_id.clone()
            ))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn step_up_supersedes_the_old_grant() {
    let clock = clock();
    let server = server(&clock);
    let (flow, read) = tokens(&server, "alice", Some("lore:read")).await;
    let req = pending(
        &server,
        &flow.client_id,
        &flow.verifier,
        Some("lore:read lore:write"),
    )
    .await;
    let view = server.consent_view(&req, Some("alice")).await.unwrap();
    let granted: Vec<_> = view
        .scopes
        .iter()
        .filter(|s| s.already_granted)
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(granted, ["lore:read"]);
    let back = server
        .decide(&req, mbr_auth_server::Decision::approve("alice"))
        .await
        .unwrap();
    let code = SecretString::from(query(&back, "code").unwrap());
    let write = server.exchange_code(exchange(&flow, code)).await.unwrap();
    assert!(
        server
            .verify(&read.access_token, &resource())
            .await
            .is_err(),
        "old grant superseded"
    );
    let who = server
        .verify(&write.access_token, &resource())
        .await
        .unwrap();
    assert!(who.has("lore:write"));
    assert_eq!(server.grants_for("alice").await.unwrap().len(), 1);
    let _ = EndReason::Superseded;
}

#[tokio::test]
async fn declined_step_up_keeps_the_old_grant() {
    let clock = clock();
    let server = server(&clock);
    let (flow, read) = tokens(&server, "alice", Some("lore:read")).await;
    let req = pending(&server, &flow.client_id, &flow.verifier, Some("lore:write")).await;
    server
        .decide(&req, mbr_auth_server::Decision::Deny)
        .await
        .unwrap();
    assert!(server.verify(&read.access_token, &resource()).await.is_ok());
}

#[tokio::test]
async fn sweep_runs_with_configured_policy() {
    let clock = clock();
    let server = server(&clock);
    let (_, tokens) = tokens(&server, "alice", None).await;
    clock.advance(Duration::from_hours(2));
    let report = server.sweep().await.unwrap();
    assert_eq!(report.tokens, 1);
    assert!(
        server
            .verify(&tokens.access_token, &resource())
            .await
            .is_err()
    );
    assert!(tokens.refresh_token.expose_secret().starts_with("mrt_"));
}
