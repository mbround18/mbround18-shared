//! `params`: `resolve_cwd` and the shared parameter structs.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{process::Command, time::Duration};

use mbr_mcp_core::{
    Error,
    params::{CwdParam, EngineParams, resolve_cwd},
};
use serde_json::Value;

#[test]
fn none_is_the_process_cwd() {
    assert_eq!(resolve_cwd(None).unwrap(), std::env::current_dir().unwrap());
}

#[test]
fn a_file_is_not_a_directory() {
    let file = tempfile::NamedTempFile::new().unwrap();
    let path = file.path().to_str().unwrap();
    let err = resolve_cwd(Some(path)).unwrap_err();
    assert!(matches!(err, Error::NotADirectory { path: ref p } if p == file.path()));
    assert_eq!(err.to_string(), format!("cwd `{path}` is not a directory"));
}

/// `HOME` cannot be changed safely in-process, so the check runs in a re-executed copy of
/// this test binary with `HOME` pointing at a tempdir.
#[test]
fn tilde_expands_via_home() {
    if let Ok(home) = std::env::var("MBR_PARAMS_CHILD_HOME") {
        assert_eq!(std::env::var("HOME").unwrap(), home);
        assert_eq!(
            resolve_cwd(Some("~/x")).unwrap(),
            std::path::Path::new(&home).join("x")
        );
        assert_eq!(resolve_cwd(Some("~")).unwrap(), std::path::Path::new(&home));
        return;
    }
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir(home.path().join("x")).unwrap();
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tilde_expands_via_home", "--test-threads=1"])
        .env("HOME", home.path())
        .env("MBR_PARAMS_CHILD_HOME", home.path())
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn engine_params_schema_has_no_descriptions() {
    fn has_description(v: &Value) -> bool {
        match v {
            Value::Object(m) => m.contains_key("description") || m.values().any(has_description),
            Value::Array(a) => a.iter().any(has_description),
            _ => false,
        }
    }
    for schema in [
        schemars::schema_for!(EngineParams),
        schemars::schema_for!(CwdParam),
    ] {
        // The struct's own doc is the root `description`, which `#[serde(flatten)]` drops;
        // what lands in a tool's schema is `properties`.
        let schema = serde_json::to_value(&schema).unwrap();
        assert!(!has_description(&schema["properties"]), "{schema}");
    }
}

#[test]
fn flattened_engine_params_add_no_descriptions() {
    #[derive(serde::Deserialize, schemars::JsonSchema)]
    #[allow(dead_code)]
    struct Tool {
        #[serde(flatten)]
        engine: EngineParams,
    }
    let schema = serde_json::to_value(schemars::schema_for!(Tool)).unwrap();
    assert!(schema.get("description").is_none(), "{schema}");
    assert!(
        schema["properties"].get("timeout_seconds").is_some(),
        "{schema}"
    );
}

#[test]
fn engine_params_default_and_timeout_or() {
    let p: EngineParams = serde_json::from_str("{}").unwrap();
    assert_eq!(
        p.timeout_or(Duration::from_secs(30)),
        Duration::from_secs(30)
    );
    let p: EngineParams =
        serde_json::from_str(r#"{"timeout_seconds": 5, "max_bytes": 9}"#).unwrap();
    assert_eq!(
        p.timeout_or(Duration::from_secs(30)),
        Duration::from_secs(5)
    );
    assert_eq!(p.max_bytes, Some(9));
}
