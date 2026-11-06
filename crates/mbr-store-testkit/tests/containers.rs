//! T019 smoke test: every helper starts, answers on loopback, is shared while held and
//! redacts its credentials.
#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_store_testkit::containers;
use secrecy::ExposeSecret as _;

fn loopback(host: &str) -> bool {
    host == "127.0.0.1" || host == "localhost" || host == "::1"
}

#[tokio::test]
#[ignore = "needs Docker; run via `make test-integration`"]
async fn helpers_start_once_on_loopback() {
    let pg = containers::postgres().await.expect("postgres");
    assert!(loopback(&pg.host), "{}", pg.host);
    assert!(pg.url.expose_secret().ends_with("/mbr_test"));
    assert_eq!(pg.app_role, containers::APP_ROLE);
    let again = containers::postgres().await.unwrap();
    assert!(std::sync::Arc::ptr_eq(&again, &pg), "shared while held");

    let mongo = containers::mongo().await.expect("mongo");
    assert!(loopback(&mongo.host));
    assert!(mongo.uri.expose_secret().ends_with("/mbr_test"));

    let redis = containers::redis().await.expect("redis");
    assert!(redis.url.expose_secret().starts_with("redis://"));

    let s3 = containers::minio().await.expect("s3");
    assert!(s3.endpoint.starts_with("http://"));
    assert_eq!(s3.bucket, containers::S3_BUCKET);
    let dbg = format!("{s3:?}");
    assert!(
        !dbg.contains("mbrtestadmin-secret"),
        "secret leaked in Debug"
    );
    let dbg = format!("{pg:?}");
    assert!(
        !dbg.contains("postgres:postgres@"),
        "password leaked in Debug"
    );
}
