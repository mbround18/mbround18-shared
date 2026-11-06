//! Env, file and memory sources, precedence and the source contract.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::collections::HashMap;

use mbr_flags::testkit::assert_source_contract;
use mbr_flags::{EnvSource, FileSource, FlagStore, FlagValue, FlagsError, FlagsSource, MemSource};
use support::{SharedEnv, TestFlags};

fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

async fn load_env(pairs: &[(&str, &str)]) -> mbr_flags::Result<mbr_flags::Partial> {
    EnvSource::for_flags_with::<TestFlags>(env(pairs))
        .load()
        .await
}

#[tokio::test]
async fn env_parses_by_field_kind() {
    for (raw, want) in [("true", true), ("1", true), ("FALSE", false), ("0", false)] {
        let p = load_env(&[("FLAG_NEW_CHECKOUT", raw)]).await.unwrap();
        assert_eq!(p["new_checkout"], FlagValue::Bool(want), "{raw}");
    }
    let p = load_env(&[("FLAG_RETRIES", "3"), ("FLAG_GREETING", "hi")])
        .await
        .unwrap();
    assert_eq!(p["retries"], FlagValue::Int(3));
    assert_eq!(p["greeting"], FlagValue::Str("hi".into()));
    assert!(
        !p.contains_key("new_checkout"),
        "unset vars contribute nothing"
    );
    assert!(
        !p.contains_key("limits"),
        "tables are not addressable from env"
    );
}

#[tokio::test]
async fn env_prefix_and_errors() {
    let p =
        EnvSource::for_flags_with::<TestFlags>(env(&[("APP_RETRIES", "4"), ("FLAG_RETRIES", "9")]))
            .prefix("APP_")
            .load()
            .await
            .unwrap();
    assert_eq!(p["retries"], FlagValue::Int(4));

    let err = load_env(&[("FLAG_NEW_CHECKOUT", "maybe")])
        .await
        .unwrap_err();
    match &err {
        FlagsError::Parse {
            source_name, key, ..
        } => {
            assert_eq!(*source_name, "env");
            assert_eq!(key, "FLAG_NEW_CHECKOUT");
        }
        other => panic!("{other:?}"),
    }
    assert!(
        !err.to_string().contains("maybe"),
        "error must not echo the value"
    );
}

#[tokio::test]
async fn file_toml_and_json() {
    let dir = tempfile::tempdir().unwrap();
    let toml = dir.path().join("flags.toml");
    std::fs::write(
        &toml,
        "new_checkout = true\ngreeting = \"hello\"\n[limits]\nmax_items = 50\n",
    )
    .unwrap();
    let p = FileSource::new(&toml).load().await.unwrap();
    assert_eq!(p["new_checkout"], FlagValue::Bool(true));
    assert_eq!(
        p["limits"],
        FlagValue::from(serde_json::json!({"max_items": 50}))
    );

    let json = dir.path().join("flags.json");
    std::fs::write(&json, r#"{"retries": 2}"#).unwrap();
    let p = FileSource::new(&json).load().await.unwrap();
    assert_eq!(p["retries"], FlagValue::Int(2));

    let yaml = dir.path().join("flags.yaml");
    std::fs::write(&yaml, "retries: 2").unwrap();
    assert!(matches!(
        FileSource::new(&yaml).load().await.unwrap_err(),
        FlagsError::UnsupportedFormat { .. }
    ));
    assert!(matches!(
        FileSource::new(dir.path().join("missing.toml"))
            .load()
            .await
            .unwrap_err(),
        FlagsError::Read { .. }
    ));
    std::fs::write(&toml, "greeting = \"unterminated").unwrap();
    let err = FileSource::new(&toml).load().await.unwrap_err();
    assert_eq!(err.kind(), "parse");
    assert!(!err.to_string().contains("unterminated"));
}

#[tokio::test]
async fn precedence_mem_file_env_and_unknown_keys_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("flags.toml");
    std::fs::write(&file, "retries = 2\ngreeting = \"file\"\nold_flag = true\n").unwrap();
    let mem = MemSource::new();
    mem.set("retries", 1_i64);
    mem.set("new_checkout", true);
    let store = FlagStore::<TestFlags>::builder()
        .source(mem)
        .source(FileSource::new(&file))
        .source(EnvSource::for_flags_with::<TestFlags>(env(&[(
            "FLAG_GREETING",
            "env",
        )])))
        .finish()
        .await
        .unwrap();
    let f = store.snapshot();
    assert!(f.new_checkout, "mem only");
    assert_eq!(f.retries, 2, "file beats mem");
    assert_eq!(f.greeting, "env", "env beats file");
}

#[tokio::test]
async fn every_source_meets_the_contract() {
    let mem = MemSource::new();
    let m = mem.clone();
    assert_source_contract(&mem, "retries", FlagValue::Int(5), move |k, v| m.set(k, v)).await;

    let shared = SharedEnv::default();
    let src = EnvSource::for_flags_with::<TestFlags>(shared.clone());
    assert_source_contract(&src, "retries", FlagValue::Int(5), move |_, _| {
        shared.set("FLAG_RETRIES", "5");
    })
    .await;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("flags.json");
    std::fs::write(&path, "{}").unwrap();
    let p = path.clone();
    assert_source_contract(
        &FileSource::new(&path),
        "retries",
        FlagValue::Int(5),
        move |k, _| {
            std::fs::write(&p, format!(r#"{{"{k}": 5}}"#)).unwrap();
        },
    )
    .await;
}
