//! T067: `MongoConfig` rules without a server.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;

use mbr_store_mongo::{MongoConfig, StoreError};

fn cfg(uri: &str) -> MongoConfig {
    MongoConfig::new(uri.to_owned())
}

fn config_msg(e: StoreError) -> String {
    match e {
        StoreError::Config(m) => m,
        other => panic!("expected Config, got {other:?}"),
    }
}

#[test]
fn database_missing_from_uri() {
    for uri in ["mongodb://127.0.0.1:27017", "mongodb://127.0.0.1:27017/"] {
        let msg = config_msg(cfg(uri).check().unwrap_err());
        assert_eq!(msg, "database missing from URI", "{uri}");
    }
}

#[test]
fn plaintext_to_remote_host_is_rejected() {
    let msg = config_msg(cfg("mongodb://db.internal/x").check().unwrap_err());
    assert_eq!(
        msg,
        "TLS required for db.internal:27017; set tls=true or opt in with danger_plaintext"
    );
    // Mixed host lists are rejected when any host is remote.
    assert!(cfg("mongodb://127.0.0.1,db.internal/x").check().is_err());
    // `tls=false` on an SRV URI is still plaintext.
    assert!(
        cfg("mongodb+srv://cluster.example.com/x?tls=false")
            .check()
            .is_err()
    );
}

#[test]
fn tls_and_loopback_pass() {
    for uri in [
        "mongodb://db.internal/x?tls=true",
        "mongodb://user:pw@db.internal/x?ssl=true",
        "mongodb+srv://cluster.example.com/x",
        "mongodb://127.0.0.1:27017/x",
        "mongodb://localhost/x",
        "mongodb://[::1]:27017/x",
    ] {
        cfg(uri).check().unwrap_or_else(|e| panic!("{uri}: {e}"));
    }
}

#[test]
fn danger_plaintext_opts_in() {
    assert!(
        cfg("mongodb://db.internal/x")
            .danger_plaintext(true)
            .check()
            .is_ok()
    );
}

#[test]
fn invalid_uri_never_echoes() {
    let msg = config_msg(cfg("not a uri with secret=hunter2").check().unwrap_err());
    assert_eq!(msg, "invalid MongoDB URI");
    let msg = config_msg(
        cfg("mongodb://user:hunter2@host/x?retryWrites=maybe")
            .check()
            .unwrap_err(),
    );
    assert!(!msg.contains("hunter2"), "{msg}");
}

#[test]
fn from_lookup_resolves_uri_file_and_flag() {
    let dir = std::env::temp_dir().join(format!("mbr-mongo-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("uri");
    std::fs::write(&path, "mongodb://127.0.0.1:27017/fromfile\n").unwrap();
    let lookup: HashMap<String, String> = [
        ("MONGODB_URI_FILE".to_owned(), path.display().to_string()),
        ("MONGODB_DANGER_PLAINTEXT".to_owned(), "yes".to_owned()),
    ]
    .into_iter()
    .collect();
    let cfg = MongoConfig::from_lookup(lookup).unwrap();
    assert!(cfg.danger_plaintext);
    cfg.check().unwrap();
    let dbg = format!("{cfg:?}");
    assert!(
        dbg.contains("[REDACTED]") && !dbg.contains("fromfile"),
        "{dbg}"
    );

    let missing: HashMap<String, String> = HashMap::new();
    let msg = config_msg(MongoConfig::from_lookup(missing).unwrap_err());
    assert!(msg.contains("MONGODB_URI"), "{msg}");

    let bad_flag: HashMap<String, String> = [
        ("MONGODB_URI".to_owned(), "mongodb://127.0.0.1/x".to_owned()),
        ("MONGODB_DANGER_PLAINTEXT".to_owned(), "maybe".to_owned()),
    ]
    .into_iter()
    .collect();
    assert!(MongoConfig::from_lookup(bad_flag).is_err());
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(feature = "clap")]
#[test]
fn mongo_args_resolve_uri_file() {
    use clap::Parser;
    use mbr_store_mongo::MongoArgs;

    #[derive(Parser)]
    struct Cli {
        #[command(flatten)]
        mongo: MongoArgs,
    }

    let dir = std::env::temp_dir().join(format!("mbr-mongo-args-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("uri");
    std::fs::write(&path, "mongodb://127.0.0.1:27017/fromargs").unwrap();
    let cli = Cli::try_parse_from(["svc", "--mongodb-uri-file", path.to_str().unwrap()]).unwrap();
    assert!(!format!("{:?}", cli.mongo).contains("fromargs"));
    let cfg = cli.mongo.into_config().unwrap();
    cfg.check().unwrap();

    let cli =
        Cli::try_parse_from(["svc", "--mongodb-uri", "mongodb://u:hunter2@127.0.0.1/x"]).unwrap();
    let dbg = format!("{:?}", cli.mongo);
    assert!(
        dbg.contains("[REDACTED]") && !dbg.contains("hunter2"),
        "{dbg}"
    );
    assert!(cli.mongo.into_config().is_ok());

    let cli = Cli::try_parse_from(["svc"]).unwrap();
    assert!(cli.mongo.into_config().is_err(), "no URI given");
    let _ = std::fs::remove_dir_all(dir);
}
