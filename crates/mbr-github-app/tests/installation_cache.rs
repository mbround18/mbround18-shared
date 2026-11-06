//! T070: installation tokens are minted once, refreshed early, shared between concurrent
//! callers, and GitHub's 401 surfaces as `Upstream`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use mbr_auth_testkit::{FakeClock, rsa_test_key};
use mbr_github_app::{GitHubAppConfig, GitHubAppError, InstallationTokens, REFRESH_MARGIN};
use mbr_testkit::Clock as _;
use secrecy::ExposeSecret as _;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use wiremock::matchers::{header, header_exists, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn rfc3339(t: SystemTime) -> String {
    OffsetDateTime::from(t).format(&Rfc3339).unwrap()
}

fn tokens(server: &MockServer, clock: &Arc<FakeClock>) -> InstallationTokens {
    let cfg = GitHubAppConfig::new(4242, rsa_test_key().pem)
        .unwrap()
        .api_url(url::Url::parse(&server.uri()).unwrap())
        .unwrap()
        .installation_id(11);
    InstallationTokens::new(cfg, clock.clone()).unwrap()
}

fn token_response(token: &str, expires_at: SystemTime) -> ResponseTemplate {
    ResponseTemplate::new(201).set_body_json(serde_json::json!({
        "token": token,
        "expires_at": rfc3339(expires_at),
    }))
}

#[tokio::test]
async fn a_token_is_minted_once_and_refreshed_five_minutes_before_expiry() {
    let server = MockServer::start().await;
    let clock = Arc::new(FakeClock::new(SystemTime::now()));
    let expires = clock.now() + Duration::from_hours(1);
    Mock::given(method("POST"))
        .and(path("/app/installations/11/access_tokens"))
        .and(header_exists("authorization"))
        .and(header("accept", "application/vnd.github+json"))
        .and(header("x-github-api-version", "2022-11-28"))
        .respond_with(token_response("ghs_first", expires))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/app/installations/11/access_tokens"))
        .respond_with(token_response(
            "ghs_second",
            expires + Duration::from_hours(1),
        ))
        .expect(1)
        .mount(&server)
        .await;

    let t = tokens(&server, &clock);
    for _ in 0..3 {
        assert_eq!(
            t.default_token().await.unwrap().expose_secret(),
            "ghs_first"
        );
    }
    // One second before the margin: still cached.
    clock.set(expires - REFRESH_MARGIN - Duration::from_secs(1));
    assert_eq!(t.token(11).await.unwrap().expose_secret(), "ghs_first");
    // At the margin: refreshed.
    clock.set(expires - REFRESH_MARGIN);
    assert_eq!(t.token(11).await.unwrap().expose_secret(), "ghs_second");
    assert_eq!(REFRESH_MARGIN, Duration::from_secs(300));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_callers_share_one_mint() {
    let server = MockServer::start().await;
    let clock = Arc::new(FakeClock::new(SystemTime::now()));
    Mock::given(method("POST"))
        .and(path("/app/installations/11/access_tokens"))
        .respond_with(
            token_response("ghs_shared", clock.now() + Duration::from_hours(1))
                .set_delay(Duration::from_millis(100)),
        )
        .expect(1)
        .mount(&server)
        .await;
    let t = Arc::new(tokens(&server, &clock));
    let results = futures::future::join_all((0..8).map(|_| {
        let t = Arc::clone(&t);
        tokio::spawn(async move { t.token(11).await.unwrap() })
    }))
    .await;
    for r in results {
        assert_eq!(r.unwrap().expose_secret(), "ghs_shared");
    }
}

#[tokio::test]
async fn a_401_from_github_is_upstream_and_a_404_is_api() {
    let server = MockServer::start().await;
    let clock = Arc::new(FakeClock::new(SystemTime::now()));
    Mock::given(method("POST"))
        .and(path("/app/installations/11/access_tokens"))
        .respond_with(ResponseTemplate::new(401).set_body_json(serde_json::json!({
            "message": "A JSON web token could not be decoded"
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/app/installations/12/access_tokens"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    let t = tokens(&server, &clock);
    let err = t.token(11).await.unwrap_err();
    assert!(matches!(err, GitHubAppError::Upstream(_)), "{err:?}");
    assert_eq!(err.code(), "upstream_unavailable");
    assert!(
        !err.to_string().contains("decoded"),
        "GitHub's body is not echoed"
    );
    let err = t.token(12).await.unwrap_err();
    assert!(
        matches!(err, GitHubAppError::Api { status: 404 }),
        "{err:?}"
    );
    assert_eq!(err.code(), "upstream_rejected");
}

#[tokio::test]
async fn invalidate_forces_a_new_mint() {
    let server = MockServer::start().await;
    let clock = Arc::new(FakeClock::new(SystemTime::now()));
    Mock::given(method("POST"))
        .and(path("/app/installations/11/access_tokens"))
        .respond_with(token_response(
            "ghs_x",
            clock.now() + Duration::from_hours(1),
        ))
        .expect(2)
        .mount(&server)
        .await;
    let t = tokens(&server, &clock);
    t.token(11).await.unwrap();
    t.token(11).await.unwrap();
    t.invalidate(11).await;
    t.token(11).await.unwrap();
}

#[tokio::test]
async fn owner_lookup_tries_orgs_then_users_and_is_remembered() {
    let server = MockServer::start().await;
    let clock = Arc::new(FakeClock::new(SystemTime::now()));
    Mock::given(method("GET"))
        .and(path("/orgs/mbround18/installation"))
        .respond_with(ResponseTemplate::new(404))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/users/mbround18/installation"))
        .and(header_exists("authorization"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({ "id": 55 })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/orgs/nobody/installation"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/users/nobody/installation"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/app/installations/55/access_tokens"))
        .respond_with(token_response(
            "ghs_55",
            clock.now() + Duration::from_hours(1),
        ))
        .expect(1)
        .mount(&server)
        .await;

    let t = tokens(&server, &clock);
    assert_eq!(t.installation_for_owner("mbround18").await.unwrap(), 55);
    assert_eq!(
        t.token_for_owner("mbround18")
            .await
            .unwrap()
            .expose_secret(),
        "ghs_55"
    );
    assert_eq!(
        t.token_for_owner("mbround18")
            .await
            .unwrap()
            .expose_secret(),
        "ghs_55"
    );

    let err = t.installation_for_owner("nobody").await.unwrap_err();
    assert!(
        matches!(err, GitHubAppError::Api { status: 404 }),
        "{err:?}"
    );
    let err = t.installation_for_owner("../app").await.unwrap_err();
    assert!(matches!(err, GitHubAppError::Config(_)), "{err:?}");
}

#[tokio::test]
async fn an_unreachable_api_is_upstream() {
    let clock = Arc::new(FakeClock::new(SystemTime::now()));
    let cfg = GitHubAppConfig::new(4242, rsa_test_key().pem)
        .unwrap()
        .api_url(url::Url::parse("http://127.0.0.1:1").unwrap())
        .unwrap();
    let t = InstallationTokens::new(cfg, clock).unwrap();
    let err = t.token(11).await.unwrap_err();
    assert!(matches!(err, GitHubAppError::Upstream(_)), "{err:?}");
}
