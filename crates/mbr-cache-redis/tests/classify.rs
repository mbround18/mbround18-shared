//! T063: `RedisError` kinds → `CacheError` per `contracts/error-classification.md`.
#![cfg(feature = "redis")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_cache_redis::{CacheError, classify};
use redis::{ErrorKind, RedisError, ServerErrorKind};

fn err(kind: ErrorKind) -> RedisError {
    RedisError::from((kind, "test"))
}

#[test]
fn transport_errors_are_unavailable_and_retryable() {
    let io = RedisError::from(std::io::Error::new(
        std::io::ErrorKind::ConnectionRefused,
        "refused",
    ));
    let cases = [
        io,
        RedisError::from(std::io::Error::new(std::io::ErrorKind::TimedOut, "slow")),
        err(ErrorKind::Io),
        err(ErrorKind::Server(ServerErrorKind::TryAgain)),
        err(ErrorKind::Server(ServerErrorKind::BusyLoading)),
        err(ErrorKind::Server(ServerErrorKind::MasterDown)),
        err(ErrorKind::Server(ServerErrorKind::Moved)),
        err(ErrorKind::Server(ServerErrorKind::ClusterDown)),
    ];
    for e in cases {
        let kind = e.kind();
        let mapped = classify(e);
        assert!(
            matches!(mapped, CacheError::Unavailable(_)),
            "{kind:?} → {mapped:?}"
        );
        assert!(mapped.is_retryable());
        assert_eq!(mapped.code(), "unavailable");
    }
}

#[test]
fn credential_and_client_problems_are_config() {
    let auth = classify(err(ErrorKind::AuthenticationFailed));
    assert!(
        matches!(auth, CacheError::Config(ref m) if m == "redis authentication failed"),
        "{auth:?}"
    );
    let client = classify(err(ErrorKind::InvalidClientConfig));
    assert!(
        matches!(client, CacheError::Config(ref m) if m == "invalid redis client configuration"),
        "{client:?}"
    );
    assert!(!auth.is_retryable() && !client.is_retryable());
}

#[test]
fn protocol_and_server_logic_errors_are_other() {
    for kind in [
        ErrorKind::Server(ServerErrorKind::ResponseError),
        ErrorKind::UnexpectedReturnType,
        ErrorKind::Parse,
        ErrorKind::Server(ServerErrorKind::NoScript),
    ] {
        let mapped = classify(err(kind));
        assert!(
            matches!(mapped, CacheError::Other(_)),
            "{kind:?} → {mapped:?}"
        );
        assert!(!mapped.is_retryable());
        assert_eq!(mapped.code(), "internal");
    }
}

#[test]
fn messages_carry_no_detail_text() {
    let e = RedisError::from((ErrorKind::Io, "boom", "redis://user:pw@host/0".to_owned()));
    let msg = classify(e).to_string();
    assert!(!msg.contains("pw") && !msg.contains("host"), "{msg}");
}

#[cfg(feature = "errors")]
#[test]
fn api_status_follows_classification() {
    use http::StatusCode;
    use mbr_errors::ApiError;
    let api: ApiError = classify(err(ErrorKind::Io)).into();
    assert_eq!(api.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(api.code(), "unavailable");
    let api: ApiError = classify(err(ErrorKind::AuthenticationFailed)).into();
    assert_eq!(api.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let api: ApiError = classify(err(ErrorKind::UnexpectedReturnType)).into();
    assert_eq!(api.status(), StatusCode::INTERNAL_SERVER_ERROR);
}
