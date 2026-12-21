//! Opening entries: sizes, stamps, hashes, and files other tools put in the hub.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{Fixture, content, hf, local};
use mbr_models::{Import, Manifest, Store};

async fn installed(fx: &Fixture, m: &Manifest, files: &[(&str, &[u8])]) -> Store {
    let store = fx.store();
    let dir = fx.files_dir(&format!("src-{}", m.name), files);
    assert!(
        store
            .import(m, &dir, Import::Copy)
            .await
            .unwrap()
            .is_complete()
    );
    store
}

#[tokio::test]
async fn opens_a_complete_entry() {
    let fx = Fixture::new();
    let (a, b) = (content(100, 1), content(50, 2));
    let files: [(&str, &[u8]); 2] = [("config.json", &a), ("w/model.bin", &b)];
    let m = local("tiny", &files);
    let store = installed(&fx, &m, &files).await;
    let inst = store.open(&m).await.unwrap();
    assert_eq!(inst.dir(), store.snapshot_dir(&m));
    assert_eq!(std::fs::read(inst.file("w/model.bin").unwrap()).unwrap(), b);
    assert!(inst.file("nope").is_none());
    assert_eq!(inst.manifest(), &m);
}

#[tokio::test]
async fn missing_entry_is_not_installed() {
    let fx = Fixture::new();
    let m = local("tiny", &[("a", &content(3, 1))]);
    let e = fx.store().open(&m).await.unwrap_err();
    assert_eq!(e.code(), "not_installed");
    assert!(e.to_string().contains("tiny"));
}

#[tokio::test]
async fn altered_and_truncated_files_are_refused() {
    let fx = Fixture::new();
    let a = content(100, 1);
    let files: [(&str, &[u8]); 1] = [("a.bin", &a)];
    let m = local("tiny", &files);
    let store = installed(&fx, &m, &files).await;
    let blob = store.blob_path(&m, &m.files[0]);

    let mut changed = a.clone();
    changed[0] ^= 1;
    std::fs::write(&blob, &changed).unwrap();
    assert_eq!(
        store.open(&m).await.unwrap_err().code(),
        "checksum_mismatch"
    );

    std::fs::write(&blob, &a[..10]).unwrap();
    let e = store.open(&m).await.unwrap_err();
    assert_eq!(e.code(), "size_mismatch");
    assert!(e.to_string().contains("a.bin"));

    std::fs::write(&blob, &a).unwrap();
    store.open(&m).await.unwrap();
}

/// What `hf download` leaves: blobs, relative snapshot links and refs, but no records.
fn foreign_download(fx: &Fixture, m: &Manifest, files: &[(&str, &[u8])]) {
    let store = fx.store();
    for (f, (_, bytes)) in m.files.iter().zip(files) {
        let blob = store.blob_path(m, f);
        std::fs::create_dir_all(blob.parent().unwrap()).unwrap();
        std::fs::write(&blob, bytes).unwrap();
        let link = store.snapshot_file(m, f);
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(mbr_models::relative_blob_link(&f.path, f.blob_name()), link)
            .unwrap();
    }
}

#[tokio::test]
async fn adopts_what_another_tool_downloaded() {
    let fx = Fixture::new();
    let (a, b) = (content(64, 3), content(65, 4));
    let files: [(&str, &[u8]); 2] = [("config.json", &a), ("vae/w.bin", &b)];
    let m = hf("tiny", "org/tiny", &files);
    foreign_download(&fx, &m, &files);
    let store = fx.store();
    let inst = store.open(&m).await.unwrap();
    assert_eq!(std::fs::read(inst.file("vae/w.bin").unwrap()).unwrap(), b);
    assert_eq!(
        store.list().unwrap().len(),
        1,
        "the manifest is now recorded"
    );
    let refs = std::fs::read_to_string(store.repo_dir(&m).join("refs/main")).unwrap();
    assert_eq!(refs, common::REV);
}

#[tokio::test]
async fn a_foreign_file_that_does_not_hash_right_is_refused() {
    let fx = Fixture::new();
    let a = content(64, 3);
    let files: [(&str, &[u8]); 1] = [("w.bin", &a)];
    let m = hf("tiny", "org/tiny", &files);
    let mut wrong = a.clone();
    wrong[10] ^= 0xff;
    foreign_download(&fx, &m, &[("w.bin", &wrong)]);
    assert_eq!(
        fx.store().open(&m).await.unwrap_err().code(),
        "checksum_mismatch"
    );
}

#[tokio::test]
async fn a_blob_without_its_link_is_linked() {
    let fx = Fixture::new();
    let a = content(64, 5);
    let files: [(&str, &[u8]); 1] = [("w.bin", &a)];
    let m = hf("tiny", "org/tiny", &files);
    let store = fx.store();
    let blob = store.blob_path(&m, &m.files[0]);
    std::fs::create_dir_all(blob.parent().unwrap()).unwrap();
    std::fs::write(&blob, &a).unwrap();
    let inst = store.open(&m).await.unwrap();
    let link = inst.file("w.bin").unwrap();
    assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!(
        std::fs::read_link(&link).unwrap(),
        mbr_models::relative_blob_link("w.bin", &common::sha(&a))
    );
}

#[tokio::test]
async fn verify_hashes_every_file_even_when_stamped() {
    let fx = Fixture::new();
    let (a, b) = (content(100, 1), content(80, 2));
    let files: [(&str, &[u8]); 2] = [("a", &a), ("b", &b)];
    let m = local("tiny", &files);
    let store = installed(&fx, &m, &files).await;
    assert!(store.verify(&m).await.unwrap().is_ok());

    // Same size, same mtime: a stamp can't see this, a full verify must.
    let blob = store.blob_path(&m, &m.files[1]);
    let mtime = std::fs::metadata(&blob).unwrap().modified().unwrap();
    let mut changed = b.clone();
    changed[5] ^= 1;
    std::fs::write(&blob, &changed).unwrap();
    std::fs::File::options()
        .write(true)
        .open(&blob)
        .unwrap()
        .set_modified(mtime)
        .unwrap();
    let report = store.verify(&m).await.unwrap();
    assert_eq!(report.damaged, vec!["b".to_owned()]);
    assert_eq!(report.checked, 2);

    std::fs::remove_file(store.snapshot_file(&m, &m.files[0])).unwrap();
    assert_eq!(
        store.verify(&m).await.unwrap().missing,
        vec!["a".to_owned()]
    );
}
