//! T035/T038: every `CredentialSpec` family against a server that requires it, the `_FILE`
//! variants through `NatsConfig::from_lookup`, and the plaintext guard.
//!
//! Needs Docker; run with `make test-integration` (every test is `#[ignore]`).
#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::time::Duration;

use mbr_events_core::EventsError;
use mbr_events_nats::{ConnState, CredentialSpec, NatsBus, NatsConfig};
use mbr_events_testkit::containers::{CredentialKind, NatsContainer, nats, with_auth};
use mbr_health::testkit::assert_check_contract;
use secrecy::ExposeSecret as _;

/// Connect with the container's own credentials and prove the connection is live.
async fn connect_ok(server: &NatsContainer) -> NatsBus {
    let bus = NatsBus::connect(&server.config()).await.expect("connect");
    assert_eq!(bus.connection().state(), ConnState::Connected);
    bus
}

/// The wrong family is rejected as a configuration error or an outage, never a hang, and
/// the error text never echoes the secret.
async fn rejects(server: &NatsContainer, credentials: CredentialSpec) {
    let mut wrong = server.config();
    wrong.credentials = credentials;
    wrong.connect_timeout = Duration::from_secs(3);
    let err = NatsBus::connect(&wrong).await.unwrap_err();
    assert!(
        matches!(err, EventsError::Config(_) | EventsError::Unavailable(_)),
        "{err:?}"
    );
    let text = err.to_string();
    assert!(!text.contains("not-the-token"), "{text}");
    assert!(!text.contains("hunter2"), "{text}");
}

/// Build a config the way a Kubernetes pod would: `NATS_*` variables, secrets from files.
fn lookup_config(server: &NatsContainer, extra: &[(&str, String)]) -> NatsConfig {
    let mut vars: HashMap<String, String> = HashMap::from([
        ("NATS_URL".to_owned(), server.url()),
        ("NATS_DANGER_PLAINTEXT".to_owned(), "true".to_owned()),
        ("NATS_CONNECT_TIMEOUT".to_owned(), "10s".to_owned()),
    ]);
    for (k, v) in extra {
        vars.insert((*k).to_owned(), v.clone());
    }
    NatsConfig::from_lookup(vars).expect("config from lookup")
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn token_connects_and_rejects_other_families() {
    let server = with_auth(CredentialKind::Token)
        .await
        .expect("nats container");
    connect_ok(&server).await;
    rejects(&server, CredentialSpec::token("not-the-token")).await;
    rejects(&server, CredentialSpec::user_pass("app", "hunter2")).await;
    rejects(&server, CredentialSpec::None).await;
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn token_file_resolves_through_lookup() {
    let server = with_auth(CredentialKind::Token)
        .await
        .expect("nats container");
    let CredentialSpec::Token { value } = server.credentials() else {
        panic!("token container")
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("token");
    std::fs::write(&path, format!("{}\n", value.expose_secret())).unwrap();
    let cfg = lookup_config(
        &server,
        &[("NATS_TOKEN_FILE", path.to_string_lossy().into_owned())],
    );
    assert_eq!(cfg.credentials.kind(), "token");
    let bus = NatsBus::connect(&cfg)
        .await
        .expect("connect via token file");
    assert_eq!(bus.connection().state(), ConnState::Connected);
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn user_pass_connects_and_rejects_other_families() {
    let server = with_auth(CredentialKind::UserPass)
        .await
        .expect("nats container");
    connect_ok(&server).await;
    rejects(&server, CredentialSpec::token("not-the-token")).await;
    rejects(&server, CredentialSpec::None).await;
    let CredentialSpec::UserPass { user, .. } = server.credentials() else {
        panic!("user/pass container")
    };
    rejects(&server, CredentialSpec::user_pass(user.clone(), "hunter2")).await;
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn password_file_resolves_through_lookup() {
    let server = with_auth(CredentialKind::UserPass)
        .await
        .expect("nats container");
    let CredentialSpec::UserPass { user, password } = server.credentials() else {
        panic!("user/pass container")
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("password");
    std::fs::write(&path, password.expose_secret()).unwrap();
    let cfg = lookup_config(
        &server,
        &[
            ("NATS_USER", user.clone()),
            ("NATS_PASSWORD_FILE", path.to_string_lossy().into_owned()),
        ],
    );
    assert_eq!(cfg.credentials.kind(), "user_pass");
    let bus = NatsBus::connect(&cfg)
        .await
        .expect("connect via password file");
    assert_eq!(bus.connection().state(), ConnState::Connected);
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn nkey_connects_and_rejects_other_families() {
    let server = with_auth(CredentialKind::NKey)
        .await
        .expect("nats container");
    connect_ok(&server).await;
    rejects(&server, CredentialSpec::token("not-the-token")).await;
    rejects(&server, CredentialSpec::None).await;
    // A different, well-formed user key is unknown to the server.
    let stranger = nkeys::KeyPair::new_user().seed().unwrap();
    rejects(&server, CredentialSpec::nkey(stranger)).await;
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn nkey_seed_file_resolves_through_lookup() {
    let server = with_auth(CredentialKind::NKey)
        .await
        .expect("nats container");
    let CredentialSpec::NKey { seed } = server.credentials() else {
        panic!("nkey container")
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("seed");
    std::fs::write(&path, seed.expose_secret()).unwrap();
    let cfg = lookup_config(
        &server,
        &[("NATS_NKEY_SEED_FILE", path.to_string_lossy().into_owned())],
    );
    assert_eq!(cfg.credentials.kind(), "nkey");
    let bus = NatsBus::connect(&cfg).await.expect("connect via seed file");
    assert_eq!(bus.connection().state(), ConnState::Connected);
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn creds_file_connects_in_operator_mode() {
    let server = with_auth(CredentialKind::Creds)
        .await
        .expect("nats container");
    let bus = connect_ok(&server).await;
    // The account must have JetStream enabled: provisioning a stream proves the limits.
    bus.ensure_stream(&mbr_events_nats::StreamSpec::new("MBR_CREDS", ["creds.>"]))
        .await
        .expect("jetstream enabled for the account");
    rejects(&server, CredentialSpec::token("not-the-token")).await;
    rejects(&server, CredentialSpec::None).await;

    // And through the variables a pod would carry.
    let CredentialSpec::Creds { path } = server.credentials() else {
        panic!("creds container")
    };
    let cfg = lookup_config(
        &server,
        &[("NATS_CREDS_FILE", path.to_string_lossy().into_owned())],
    );
    assert_eq!(cfg.credentials.kind(), "creds");
    let bus = NatsBus::connect(&cfg)
        .await
        .expect("connect via NATS_CREDS_FILE");
    assert_eq!(bus.connection().state(), ConnState::Connected);
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn plaintext_refused_without_danger_flag() {
    let server = nats().await.expect("nats container");
    let mut cfg = server.config();
    cfg.danger_plaintext = false;
    cfg.connect_timeout = Duration::from_secs(3);
    // `require_tls` makes the handshake fail against a plaintext server: the client refuses to
    // speak in the clear, and the error never carries the URL.
    let err = NatsBus::connect(&cfg).await.unwrap_err();
    assert!(
        matches!(err, EventsError::Config(_) | EventsError::Unavailable(_)),
        "{err:?}"
    );
    let text = err.to_string();
    assert!(!text.contains(&server.url()), "{text}");
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn connection_manager_honours_the_health_check_contract() {
    let server = nats().await.expect("nats container");
    let bus = connect_ok(&server).await;
    assert_check_contract(bus.connection().as_ref()).await;
    assert_check_contract(&bus).await;
}
