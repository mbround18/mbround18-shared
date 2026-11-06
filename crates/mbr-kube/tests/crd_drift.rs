//! The committed CRD YAML matches the Rust type (contracts: CRD drift).
//!
//! On failure, regenerate with
//! `cargo run -p mbr-kube --example controller --features controller,crd -- crd --out crates/mbr-kube/examples/crds`
//! and commit the result.
#![cfg(feature = "crd")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../examples/support/example_cr.rs"]
#[allow(dead_code)]
mod example_cr;

use example_cr::ExampleCr;
use kube::CustomResourceExt;
use mbr_kube::crd::{CrdArgs, print_yaml, write_all};

const COMMITTED: &str = include_str!("../examples/crds/examplecrs.mbround18.dev.yaml");

#[test]
fn committed_crd_matches_the_type() {
    let yaml = print_yaml::<ExampleCr>().unwrap();
    assert!(
        yaml == COMMITTED,
        "examples/crds/examplecrs.mbround18.dev.yaml is stale; regenerate it (see this file's header)"
    );
}

#[test]
fn crd_carries_the_derive_attributes() {
    let crd = ExampleCr::crd();
    assert_eq!(
        crd.metadata.name.as_deref(),
        Some("examplecrs.mbround18.dev")
    );
    assert_eq!(crd.spec.scope, "Namespaced");
    assert_eq!(crd.spec.names.short_names, Some(vec!["excr".to_owned()]));
    let version = &crd.spec.versions[0];
    assert!(version.subresources.as_ref().unwrap().status.is_some());
    let yaml = print_yaml::<ExampleCr>().unwrap();
    assert!(yaml.contains("maximum: 10"), "schemars range survives");
}

#[test]
fn write_all_names_files_plural_dot_group() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("crds");
    let paths = write_all(&out, &[ExampleCr::crd]).unwrap();
    assert_eq!(paths, [out.join("examplecrs.mbround18.dev.yaml")]);
    assert_eq!(std::fs::read_to_string(&paths[0]).unwrap(), COMMITTED);
}

#[test]
fn args_without_out_print_documents() {
    let mut buf = Vec::new();
    CrdArgs { out: None }
        .run_to(&[ExampleCr::crd, ExampleCr::crd], &mut buf)
        .unwrap();
    let text = String::from_utf8(buf).unwrap();
    assert_eq!(text, format!("{COMMITTED}---\n{COMMITTED}"));
}

#[test]
fn args_with_out_write_files_and_print_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut buf = Vec::new();
    CrdArgs {
        out: Some(dir.path().to_owned()),
    }
    .run_to(&[ExampleCr::crd], &mut buf)
    .unwrap();
    assert_eq!(buf, b"");
    assert!(dir.path().join("examplecrs.mbround18.dev.yaml").is_file());
}
