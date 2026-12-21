//! Paths: where the hub and records are, and the Hugging Face layout inside them.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::HashMap;
use std::path::PathBuf;

use common::{Fixture, content, hf, local};
use mbr_models::{Folders, relative_blob_link};

fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

#[test]
fn resolution_order() {
    let f = Folders::resolve(&env(&[("HOME", "/h")]));
    assert_eq!(f.hf_home, PathBuf::from("/h/.cache/huggingface"));
    assert_eq!(f.hub, PathBuf::from("/h/.cache/huggingface/hub"));
    assert_eq!(f.records, PathBuf::from("/h/.cache/huggingface/mbr"));

    let f = Folders::resolve(&env(&[("HOME", "/h"), ("XDG_CACHE_HOME", "/x")]));
    assert_eq!(f.hub, PathBuf::from("/x/huggingface/hub"));

    let f = Folders::resolve(&env(&[("HOME", "/h"), ("HF_HOME", "/hf")]));
    assert_eq!(f.hub, PathBuf::from("/hf/hub"));
    assert_eq!(f.records, PathBuf::from("/hf/mbr"));

    let f = Folders::resolve(&env(&[
        ("HF_HOME", "/hf"),
        ("HUGGINGFACE_HUB_CACHE", "/old"),
    ]));
    assert_eq!(f.hub, PathBuf::from("/old"));
    let f = Folders::resolve(&env(&[
        ("HF_HOME", "/hf"),
        ("HUGGINGFACE_HUB_CACHE", "/old"),
        ("HF_HUB_CACHE", "/new"),
    ]));
    assert_eq!(f.hub, PathBuf::from("/new"));
    assert_eq!(
        f.records,
        PathBuf::from("/hf/mbr"),
        "records follow HF_HOME, not the hub"
    );
}

#[test]
fn offline_from_the_environment() {
    let fx = Fixture::new();
    let store = fx
        .builder()
        .env(env(&[("HF_HUB_OFFLINE", "yes")]))
        .finish()
        .unwrap();
    assert!(store.is_offline());
    let store = fx
        .builder()
        .env(env(&[("HF_HUB_OFFLINE", "0")]))
        .finish()
        .unwrap();
    assert_eq!(store.is_offline(), !cfg!(feature = "download"));
}

#[test]
fn hub_paths() {
    let fx = Fixture::new();
    let store = fx.store();
    let a = content(3, 1);
    let m = hf("tiny", "org/tiny", &[("vae/config.json", &a)]);
    let repo = fx.hub.join("models--org--tiny");
    assert_eq!(store.repo_dir(&m), repo);
    assert_eq!(
        store.snapshot_dir(&m),
        repo.join("snapshots").join(common::REV)
    );
    assert_eq!(
        store.snapshot_file(&m, &m.files[0]),
        repo.join("snapshots")
            .join(common::REV)
            .join("vae")
            .join("config.json")
    );
    assert_eq!(
        store.blob_path(&m, &m.files[0]),
        repo.join("blobs").join(common::sha(&a))
    );
    assert_eq!(
        store.repo_dir(&local("font", &[("f", &a)])),
        fx.hub.join("models--local--font")
    );
    assert_eq!(relative_blob_link("a", "b"), PathBuf::from("../../blobs/b"));
}
