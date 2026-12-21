//! Importing files already on disk.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::os::unix::fs::MetadataExt;

use common::{Fixture, content, local};
use mbr_models::Import;

#[tokio::test]
async fn link_shares_the_inode_and_copy_does_not() {
    let fx = Fixture::new();
    let a = content(1000, 1);
    let files: [(&str, &[u8]); 1] = [("w/a.bin", &a)];
    let src = fx.files_dir("src", &files);
    let src_ino = std::fs::metadata(src.join("w/a.bin")).unwrap().ino();

    let m = local("linked", &files);
    let store = fx.store();
    let r = store.import(&m, &src, Import::Link).await.unwrap();
    assert_eq!(r.adopted, vec!["w/a.bin".to_owned()]);
    assert_eq!(
        std::fs::metadata(store.blob_path(&m, &m.files[0]))
            .unwrap()
            .ino(),
        src_ino
    );
    store.open(&m).await.unwrap();

    let fx2 = Fixture::new();
    let store2 = fx2.store();
    store2.import(&m, &src, Import::Copy).await.unwrap();
    assert_ne!(
        std::fs::metadata(store2.blob_path(&m, &m.files[0]))
            .unwrap()
            .ino(),
        src_ino
    );
    assert!(src.join("w/a.bin").exists());
}

#[tokio::test]
async fn move_takes_the_file() {
    let fx = Fixture::new();
    let a = content(10, 1);
    let files: [(&str, &[u8]); 1] = [("a", &a)];
    let src = fx.files_dir("src", &files);
    let m = local("moved", &files);
    let store = fx.store();
    store.import(&m, &src, Import::Move).await.unwrap();
    assert!(!src.join("a").exists());
    store.open(&m).await.unwrap();
}

#[tokio::test]
async fn a_symlinked_source_links_its_target() {
    let fx = Fixture::new();
    let a = content(10, 7);
    let real = fx.files_dir("real", &[("a", &a)]);
    let via = fx.dir.path().join("via");
    std::fs::create_dir_all(&via).unwrap();
    std::os::unix::fs::symlink(real.join("a"), via.join("a")).unwrap();
    let m = local("via", &[("a", &a)]);
    let store = fx.store();
    store.import(&m, &via, Import::Link).await.unwrap();
    let blob = store.blob_path(&m, &m.files[0]);
    assert!(
        !std::fs::symlink_metadata(&blob).unwrap().is_symlink(),
        "the blob is a real file"
    );
    assert_eq!(
        std::fs::metadata(&blob).unwrap().ino(),
        std::fs::metadata(real.join("a")).unwrap().ino()
    );
}

#[tokio::test]
async fn mismatched_files_stay_and_are_reported() {
    let fx = Fixture::new();
    let (a, b) = (content(10, 1), content(10, 2));
    let m = local("tiny", &[("a", &a), ("b", &b)]);
    let mut wrong = b.clone();
    wrong[0] ^= 1;
    let src = fx.files_dir("src", &[("a", &a), ("b", &wrong)]);
    let store = fx.store();
    let r = store.import(&m, &src, Import::Move).await.unwrap();
    assert_eq!(r.adopted, vec!["a".to_owned()]);
    assert_eq!(r.rejected.len(), 1);
    assert_eq!(r.rejected[0].0, "b");
    assert!(
        src.join("b").exists(),
        "a rejected file is left where it was"
    );
    assert!(!r.is_complete());
    assert!(
        store.list().unwrap().is_empty(),
        "an incomplete import records nothing"
    );
    assert_eq!(store.open(&m).await.unwrap_err().code(), "not_installed");

    let missing = fx.files_dir("partial", &[("a", &a)]);
    let r = store.import(&m, &missing, Import::Copy).await.unwrap();
    assert_eq!(r.rejected, vec![("b".to_owned(), "missing".to_owned())]);
}
