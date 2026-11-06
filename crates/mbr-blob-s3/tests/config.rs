//! T040/T045: `S3Config::from_lookup` and `BucketPrefix` rules, offline.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::io::Write as _;

use mbr_blob_core::BlobError;
use mbr_blob_s3::{BucketPrefix, S3BlobStore, S3Config};
use secrecy::ExposeSecret as _;

fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn base() -> HashMap<String, String> {
    env(&[
        ("S3_ENDPOINT", "http://localhost:9000"),
        ("S3_ALLOW_HTTP", "true"),
        ("S3_BUCKET", "uploads/tenant-a"),
        ("S3_ACCESS_KEY_ID", "AKIAEXAMPLE"),
        ("S3_SECRET_ACCESS_KEY", "hunter2"),
    ])
}

#[test]
fn full_config_from_lookup() {
    let cfg = S3Config::from_lookup(base()).unwrap();
    assert_eq!(
        cfg.endpoint.as_ref().unwrap().as_str(),
        "http://localhost:9000/"
    );
    assert!(cfg.public_endpoint.is_none());
    assert_eq!(cfg.bucket.bucket(), "uploads");
    assert_eq!(cfg.bucket.prefix(), "tenant-a/");
    assert_eq!(cfg.region, "us-east-1");
    assert_eq!(cfg.access_key_id, "AKIAEXAMPLE");
    assert_eq!(cfg.secret_access_key.expose_secret(), "hunter2");
    assert!(
        cfg.path_style,
        "path style defaults on with a custom endpoint"
    );
    assert!(cfg.allow_http);
    assert_eq!(cfg.cors_origins, Vec::<String>::new());
    let debug = format!("{cfg:?}");
    assert!(!debug.contains("hunter2"), "{debug}");
}

#[test]
fn optional_settings() {
    let mut e = base();
    e.insert("S3_REGION".into(), "eu-west-1".into());
    e.insert("S3_PUBLIC_ENDPOINT".into(), "https://files.example".into());
    e.insert("S3_PATH_STYLE".into(), "0".into());
    e.insert(
        "S3_CORS_ORIGINS".into(),
        "https://app.example, https://admin.example,".into(),
    );
    let cfg = S3Config::from_lookup(e).unwrap();
    assert_eq!(cfg.region, "eu-west-1");
    assert_eq!(
        cfg.public_endpoint.unwrap().as_str(),
        "https://files.example/"
    );
    assert!(!cfg.path_style);
    assert_eq!(
        cfg.cors_origins,
        ["https://app.example", "https://admin.example"]
    );
}

#[test]
fn secret_from_file_and_base64() {
    let mut f = tempfile::NamedTempFile::new().unwrap();
    f.write_all(b"from-file\n").unwrap();
    let mut e = base();
    e.remove("S3_SECRET_ACCESS_KEY");
    e.insert(
        "S3_SECRET_ACCESS_KEY_FILE".into(),
        f.path().to_str().unwrap().to_owned(),
    );
    let cfg = S3Config::from_lookup(e).unwrap();
    assert_eq!(cfg.secret_access_key.expose_secret(), "from-file");

    let mut e = base();
    e.remove("S3_SECRET_ACCESS_KEY");
    e.insert("S3_SECRET_ACCESS_KEY_BASE64".into(), "aHVudGVyMg==".into());
    let cfg = S3Config::from_lookup(e).unwrap();
    assert_eq!(cfg.secret_access_key.expose_secret(), "hunter2");
}

#[test]
fn missing_and_malformed_are_config_errors() {
    for missing in ["S3_BUCKET", "S3_ACCESS_KEY_ID", "S3_SECRET_ACCESS_KEY"] {
        let mut e = base();
        e.remove(missing);
        let err = S3Config::from_lookup(e).unwrap_err();
        assert!(matches!(err, BlobError::Config(_)), "{missing}: {err}");
        assert!(err.to_string().contains(missing), "{missing}: {err}");
    }
    let mut e = base();
    e.insert("S3_ENDPOINT".into(), "not a url".into());
    assert!(matches!(
        S3Config::from_lookup(e).unwrap_err(),
        BlobError::Config(_)
    ));
    let mut e = base();
    e.insert("S3_ALLOW_HTTP".into(), "maybe".into());
    assert!(matches!(
        S3Config::from_lookup(e).unwrap_err(),
        BlobError::Config(_)
    ));
}

#[test]
fn http_endpoint_needs_allow_http() {
    let mut e = base();
    e.remove("S3_ALLOW_HTTP");
    let err = S3Config::from_lookup(e).unwrap_err();
    assert!(err.to_string().contains("S3_ALLOW_HTTP"), "{err}");

    // The same guard applies when a config is built by hand.
    let mut cfg = S3Config::from_lookup(base()).unwrap();
    cfg.allow_http = false;
    assert!(matches!(
        S3BlobStore::connect(cfg).unwrap_err(),
        BlobError::Config(_)
    ));
}

#[test]
fn connect_is_offline() {
    let cfg = S3Config::from_lookup(base()).unwrap();
    let store = S3BlobStore::connect(cfg).unwrap();
    let debug = format!("{store:?}");
    assert!(debug.contains("uploads"), "{debug}");
    assert!(!debug.contains("hunter2"), "{debug}");
    assert_eq!(store.default_cors(), Vec::new());
}

#[test]
fn bucket_prefix_rules() {
    let bp = BucketPrefix::parse("my-bucket").unwrap();
    assert_eq!(bp.bucket(), "my-bucket");
    assert_eq!(bp.prefix(), "");
    assert_eq!(bp.to_string(), "my-bucket/");

    let bp = BucketPrefix::parse("my-bucket/a/b/").unwrap();
    assert_eq!(bp.prefix(), "a/b/");
    let bp: BucketPrefix = "my.bucket.v2/x".parse().unwrap();
    assert_eq!(bp.prefix(), "x/");

    for bad in [
        "ab",
        "-lead",
        "trail-",
        ".dot",
        "has..dots",
        "UPPER",
        "under_score",
        "sp ace",
        &"a".repeat(64),
    ] {
        let err = BucketPrefix::parse(bad).unwrap_err();
        assert!(matches!(err, BlobError::Config(_)), "{bad}: {err}");
    }
    assert!(matches!(
        BucketPrefix::parse("ok-bucket/a//b").unwrap_err(),
        BlobError::InvalidKey(_)
    ));
    assert!(matches!(
        BucketPrefix::parse("ok-bucket/../x").unwrap_err(),
        BlobError::InvalidKey(_)
    ));
}
