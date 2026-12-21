//! Listing, removing and views.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{Fixture, content, hf, local};
use mbr_models::{Import, Manifest, State, Store};

async fn put(fx: &Fixture, store: &Store, m: &Manifest, files: &[(&str, &[u8])]) {
    let dir = fx.files_dir(&format!("src-{}", m.name), files);
    assert!(
        store
            .import(m, &dir, Import::Copy)
            .await
            .unwrap()
            .is_complete()
    );
}

#[tokio::test]
async fn list_reports_size_use_and_state() {
    let fx = Fixture::new();
    let store = fx.store();
    let (a, b) = (content(100, 1), content(30, 2));
    let one = local("one", &[("a", &a), ("copy-of-a", &a)]);
    let two = hf("two", "org/two", &[("b", &b)]);
    put(&fx, &store, &one, &[("a", &a), ("copy-of-a", &a)]).await;
    put(&fx, &store, &two, &[("b", &b)]).await;

    let list = store.list().unwrap();
    assert_eq!(
        list.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(),
        ["one", "two"]
    );
    assert_eq!(list[0].size, 100, "a blob shared by two paths counts once");
    assert_eq!(list[0].repo, "local/one");
    assert_eq!(list[1].repo, "org/two");
    assert!(
        list.iter()
            .all(|l| l.state == State::Ok && l.last_used.is_none())
    );

    drop(store.open(&two).await.unwrap());
    assert!(store.list().unwrap()[1].last_used.is_some());

    std::fs::write(store.blob_path(&two, &two.files[0]), b"x").unwrap();
    assert_eq!(
        store.list().unwrap()[1].state,
        State::Damaged {
            files: vec!["b".into()]
        }
    );
    std::fs::remove_file(store.snapshot_file(&one, &one.files[0])).unwrap();
    assert_eq!(
        store.list().unwrap()[0].state,
        State::Incomplete {
            missing: vec!["a".into()]
        }
    );
}

#[tokio::test]
async fn remove_frees_unshared_blobs_and_keeps_others() {
    let fx = Fixture::new();
    let store = fx.store();
    let (a, b) = (content(100, 1), content(40, 2));
    // Two entries from one repository share blob `a`.
    let first = hf("first", "org/repo", &[("a", &a), ("b", &b)]);
    let second = hf("second", "org/repo", &[("a", &a)]);
    let mut second = second;
    second.revision = "f".repeat(40);
    put(&fx, &store, &first, &[("a", &a), ("b", &b)]).await;
    put(&fx, &store, &second, &[("a", &a)]).await;

    let freed = store.remove(&first).unwrap();
    assert_eq!(freed, 40, "only b is unshared");
    assert!(!store.snapshot_dir(&first).exists());
    assert!(store.blob_path(&first, &first.files[0]).exists());
    assert!(!store.repo_dir(&first).join("refs/main").exists());
    store.open(&second).await.unwrap();
    assert_eq!(store.list().unwrap().len(), 1);

    assert_eq!(store.remove(&second).unwrap(), 100);
    assert!(
        !store.repo_dir(&second).exists(),
        "an emptied repository folder goes"
    );
}

#[tokio::test]
async fn remove_refuses_while_in_use() {
    let fx = Fixture::new();
    let store = fx.store();
    let a = content(10, 1);
    let m = local("busy", &[("a", &a)]);
    put(&fx, &store, &m, &[("a", &a)]).await;
    let held = store.open(&m).await.unwrap();
    let clone = held.clone();
    drop(held);
    assert_eq!(store.remove(&m).unwrap_err().code(), "in_use");
    drop(clone);
    store.remove(&m).unwrap();
}

#[tokio::test]
async fn views_combine_entries() {
    let fx = Fixture::new();
    let store = fx.store();
    let (weights, encoder) = (content(10, 1), content(20, 2));
    let small = hf(
        "small",
        "org/small",
        &[("w-2b.bin", &weights), ("enc/t5.gguf", &encoder)],
    );
    let big = hf("big", "org/big", &[("w-13b.bin", &encoder)]);
    put(
        &fx,
        &store,
        &small,
        &[("w-2b.bin", &weights), ("enc/t5.gguf", &encoder)],
    )
    .await;
    put(&fx, &store, &big, &[("w-13b.bin", &encoder)]).await;
    let (s, g) = (
        store.open(&small).await.unwrap(),
        store.open(&big).await.unwrap(),
    );

    let dir = store.view("ltx-video", &[&s, &g]).unwrap();
    assert_eq!(std::fs::read(dir.join("enc/t5.gguf")).unwrap(), encoder);
    assert_eq!(std::fs::read(dir.join("w-13b.bin")).unwrap(), encoder);
    assert_eq!(store.view("ltx-video", &[&s]).unwrap(), dir);
    assert!(!dir.join("w-13b.bin").exists(), "rebuilt on each call");

    let e = store.view("clash", &[&g, &g]).unwrap_err();
    assert_eq!(e.code(), "bad_manifest");
    assert_eq!(
        store.view("Bad Name", &[&s]).unwrap_err().code(),
        "bad_manifest"
    );
}
