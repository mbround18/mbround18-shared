//! `PodEnv` resolution over an in-memory `Lookup` (no process env).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;

use mbr_kube::{Error, PodEnv};

fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

#[test]
fn all_three_set() {
    let p = PodEnv::from_lookup(&env(&[
        ("POD_NAME", "api-7c9f"),
        ("POD_NAMESPACE", "shop"),
        ("NODE_NAME", "node-a"),
    ]))
    .unwrap();
    assert_eq!(p.pod_name, "api-7c9f");
    assert_eq!(p.pod_namespace, "shop");
    assert_eq!(p.node_name.as_deref(), Some("node-a"));
    let dbg = format!("{p:?}");
    assert!(dbg.contains("api-7c9f") && dbg.contains("shop") && dbg.contains("node-a"));
}

#[test]
fn node_name_is_optional() {
    let p = PodEnv::from_lookup(&env(&[("POD_NAME", "a"), ("POD_NAMESPACE", "b")])).unwrap();
    assert_eq!(p.node_name, None);
    let p = PodEnv::from_lookup(&env(&[
        ("POD_NAME", "a"),
        ("POD_NAMESPACE", "b"),
        ("NODE_NAME", ""),
    ]))
    .unwrap();
    assert_eq!(p.node_name, None);
}

#[test]
fn missing_namespace() {
    let err = PodEnv::from_lookup(&env(&[("POD_NAME", "a")])).unwrap_err();
    assert!(matches!(err, Error::MissingEnv("POD_NAMESPACE")));
}

#[test]
fn empty_pod_name_counts_as_missing_and_is_reported_first() {
    let err = PodEnv::from_lookup(&env(&[("POD_NAME", "")])).unwrap_err();
    assert!(matches!(err, Error::MissingEnv("POD_NAME")));
}
