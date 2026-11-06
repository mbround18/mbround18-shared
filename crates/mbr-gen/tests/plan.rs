//! `plan_new`, `FilePlan` display and `apply`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_gen::{Action, Error, Kind, Manifest, Owner, Rendered, apply, plan_new};

mod common;

fn rendered() -> Vec<Rendered> {
    let file = |dest: &str, len: usize, owner| Rendered {
        dest: dest.to_owned(),
        bytes: vec![b'x'; len],
        owner,
    };
    vec![
        file("Cargo.toml", 1229, Owner::Generator),
        file("README.md", 40, Owner::User),
        file("src/lib.rs", 10, Owner::Generator),
    ]
}

#[test]
fn empty_dir_is_all_create() {
    let tmp = tempfile::tempdir().unwrap();
    let plan = plan_new(&tmp.path().join("new"), &rendered(), false).unwrap();
    assert!(plan.files.iter().all(|f| f.action == Action::Create));
    let paths: Vec<_> = plan.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["Cargo.toml", "README.md", "src/lib.rs"]);
    assert_eq!(plan.files[0].size, 1229);
    assert_eq!(
        plan.to_string().lines().next().unwrap(),
        "create  Cargo.toml  1.2 KiB"
    );
}

#[test]
fn non_empty_dir_is_refused_without_force() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("README.md"), "mine").unwrap();
    std::fs::write(tmp.path().join("other"), "").unwrap();
    match plan_new(tmp.path(), &rendered(), false) {
        Err(Error::NotEmpty {
            would_overwrite, ..
        }) => assert_eq!(would_overwrite, ["README.md"]),
        other => panic!("{other:?}"),
    }
    let plan = plan_new(tmp.path(), &rendered(), true).unwrap();
    assert_eq!(plan.files[1].action, Action::Overwrite);
    assert_eq!(plan.files[0].action, Action::Create);
}

#[test]
fn a_git_dir_alone_counts_as_empty() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir(tmp.path().join(".git")).unwrap();
    assert!(plan_new(tmp.path(), &rendered(), false).is_ok());
}

#[test]
fn apply_writes_and_hashes_generator_files_only() {
    let tmp = tempfile::tempdir().unwrap();
    let files = rendered();
    let plan = plan_new(tmp.path(), &files, false).unwrap();
    let mut manifest = Manifest::new(&common::spec(Kind::Lib, &[]), 1);
    let written = apply(tmp.path(), &plan, &files, &[], &mut manifest).unwrap();
    assert_eq!(written.len(), 3);
    assert_eq!(
        std::fs::read(tmp.path().join("src/lib.rs")).unwrap(),
        b"xxxxxxxxxx"
    );
    let keys: Vec<_> = manifest.files.keys().map(String::as_str).collect();
    assert_eq!(keys, ["Cargo.toml", "src/lib.rs"]);
    assert!(manifest.files.values().all(|h| h.starts_with("sha256:")));

    manifest.save(tmp.path()).unwrap();
    let loaded = Manifest::load(tmp.path()).unwrap();
    assert_eq!(loaded.files, manifest.files);
    assert_eq!(loaded.spec().unwrap(), common::spec(Kind::Lib, &[]));
}
