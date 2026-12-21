//! `ensure` and `pin` against a fake Hub.
#![cfg(feature = "download")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::{Arc, Mutex};

use common::hub::FakeHub;
use common::{Fixture, REV, content, hf, sha};
use mbr_models::{Fetch, Manifest, Phase, Source, Store};
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

fn store(fx: &Fixture, hub: &FakeHub) -> Store {
    fx.builder()
        .endpoint(hub.endpoint())
        .no_token()
        .finish()
        .unwrap()
}

#[tokio::test]
async fn fresh_install_matches_the_hub_layout_and_second_call_is_offline() {
    let fx = Fixture::new();
    let hub = FakeHub::start().await;
    let (a, b) = (content(1000, 1), content(70_000, 2));
    let files: [(&str, &[u8]); 2] = [("config.json", &a), ("vae/w.safetensors", &b)];
    for (p, body) in files {
        hub.serve("org/tiny", REV, p, body, true).await;
    }
    let m = hf("tiny", "org/tiny", &files);
    let store = store(&fx, &hub);
    let inst = store.ensure(&m, &Fetch::default()).await.unwrap();
    assert_eq!(
        std::fs::read(inst.file("vae/w.safetensors").unwrap()).unwrap(),
        b
    );

    let repo = fx.hub.join("models--org--tiny");
    assert_eq!(
        std::fs::read_to_string(repo.join("refs/main")).unwrap(),
        REV
    );
    let link = repo.join("snapshots").join(REV).join("vae/w.safetensors");
    assert_eq!(
        std::fs::read_link(&link).unwrap().to_str().unwrap(),
        format!("../../../blobs/{}", sha(&b))
    );
    assert!(repo.join("blobs").join(sha(&a)).is_file());
    assert!(fx.records.join("manifests/tiny.toml").is_file());

    let before = hub.cdn.received_requests().await.unwrap().len();
    drop(inst);
    store.ensure(&m, &Fetch::default()).await.unwrap();
    assert_eq!(
        hub.cdn.received_requests().await.unwrap().len(),
        before,
        "no new requests"
    );
    assert_eq!(hub.api.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn offline_refuses_without_a_request() {
    let fx = Fixture::new();
    let hub = FakeHub::start().await;
    let a = content(10, 1);
    let m = hf("tiny", "org/tiny", &[("a", &a)]);
    let store = fx
        .builder()
        .endpoint(hub.endpoint())
        .offline(true)
        .finish()
        .unwrap();
    let e = store.ensure(&m, &Fetch::default()).await.unwrap_err();
    assert_eq!(e.code(), "offline");
    assert!(e.to_string().contains("tiny"));
    assert!(hub.api.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn source_errors() {
    let fx = Fixture::new();
    let hub = FakeHub::start().await;
    let a = content(10, 1);
    let store = store(&fx, &hub);
    let e = store
        .ensure(&hf("gone", "org/gone", &[("a", &a)]), &Fetch::default())
        .await
        .unwrap_err();
    assert_eq!(e.code(), "not_found");
    assert!(e.to_string().contains("gone: a"), "{e}");

    Mock::given(path(format!("/org/broken/resolve/{REV}/a")))
        .respond_with(ResponseTemplate::new(503))
        .mount(&hub.api)
        .await;
    let e = store
        .ensure(&hf("broken", "org/broken", &[("a", &a)]), &Fetch::default())
        .await
        .unwrap_err();
    assert_eq!(e.code(), "unreachable");

    let dead = fx
        .builder()
        .endpoint("http://127.0.0.1:9")
        .no_token()
        .finish()
        .unwrap();
    let e = dead
        .ensure(&hf("x", "org/x", &[("a", &a)]), &Fetch::default())
        .await
        .unwrap_err();
    assert_eq!(e.code(), "unreachable");

    let local = common::local("loose", &[("a", &a)]);
    assert_eq!(
        store
            .ensure(&local, &Fetch::default())
            .await
            .unwrap_err()
            .code(),
        "not_installed"
    );
}

#[tokio::test]
async fn resumes_a_partial_file() {
    let fx = Fixture::new();
    let hub = FakeHub::start().await;
    let body = content(100_000, 3);
    hub.serve("org/big", REV, "w.bin", &body, true).await;
    let m = hf("big", "org/big", &[("w.bin", &body)]);
    let store = store(&fx, &hub);
    let partial = format!("{}.incomplete", store.blob_path(&m, &m.files[0]).display());
    std::fs::create_dir_all(store.repo_dir(&m).join("blobs")).unwrap();
    std::fs::write(&partial, &body[..40_000]).unwrap();

    store.ensure(&m, &Fetch::default()).await.unwrap();
    let reqs = hub.cdn_requests(&body).await;
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].headers.get("range").unwrap(), "bytes=40000-");
    assert!(!std::path::Path::new(&partial).exists());
}

#[tokio::test]
async fn restarts_when_the_source_ignores_range() {
    let fx = Fixture::new();
    let hub = FakeHub::start().await;
    let body = content(50_000, 4);
    hub.serve("org/big", REV, "w.bin", &body, false).await;
    let m = hf("big", "org/big", &[("w.bin", &body)]);
    let store = store(&fx, &hub);
    let partial = format!("{}.incomplete", store.blob_path(&m, &m.files[0]).display());
    std::fs::create_dir_all(store.repo_dir(&m).join("blobs")).unwrap();
    std::fs::write(&partial, &body[..10_000]).unwrap();
    let inst = store.ensure(&m, &Fetch::default()).await.unwrap();
    assert_eq!(std::fs::read(inst.file("w.bin").unwrap()).unwrap(), body);
}

#[tokio::test]
async fn wrong_bytes_leave_nothing_behind() {
    let fx = Fixture::new();
    let hub = FakeHub::start().await;
    let body = content(5000, 5);
    let mut wrong = body.clone();
    wrong[100] ^= 1;
    hub.serve("org/bad", REV, "w.bin", &wrong, true).await;
    let m = hf("bad", "org/bad", &[("w.bin", &body)]);
    let store = store(&fx, &hub);
    let e = store.ensure(&m, &Fetch::default()).await.unwrap_err();
    assert_eq!(e.code(), "checksum_mismatch");
    assert!(e.to_string().contains("w.bin"));
    let blob = store.blob_path(&m, &m.files[0]);
    assert!(!blob.exists());
    assert!(!std::path::Path::new(&format!("{}.incomplete", blob.display())).exists());
    assert!(!store.snapshot_file(&m, &m.files[0]).exists());

    let short = &body[..4000];
    let fx2 = Fixture::new();
    let hub2 = FakeHub::start().await;
    hub2.serve("org/bad", REV, "w.bin", short, true).await;
    let e = store_for(&fx2, &hub2)
        .ensure(&m, &Fetch::default())
        .await
        .unwrap_err();
    assert_eq!(e.code(), "size_mismatch");
}

fn store_for(fx: &Fixture, hub: &FakeHub) -> Store {
    store(fx, hub)
}

#[tokio::test]
async fn cancel_leaves_only_a_partial_file() {
    let fx = Fixture::new();
    let hub = FakeHub::start().await;
    let body = content(4 << 20, 6);
    hub.serve("org/big", REV, "w.bin", &body, true).await;
    let m = hf("big", "org/big", &[("w.bin", &body)]);
    let store = store(&fx, &hub);
    let token = CancellationToken::new();
    let t = token.clone();
    let fetch = Fetch::default().cancel(token).progress(move |p| {
        if p.phase == Phase::Downloading {
            t.cancel();
        }
    });
    let e = store.ensure(&m, &fetch).await.unwrap_err();
    assert_eq!(e.code(), "cancelled");
    let blob = store.blob_path(&m, &m.files[0]);
    assert!(!blob.exists());
    assert!(std::path::Path::new(&format!("{}.incomplete", blob.display())).exists());
    assert!(!store.snapshot_file(&m, &m.files[0]).exists());

    // And it resumes from there.
    store.ensure(&m, &Fetch::default()).await.unwrap();
    let reqs = hub.cdn_requests(&body).await;
    assert!(reqs[1].headers.get("range").is_some());
}

#[tokio::test]
async fn too_little_space_is_refused_before_any_request() {
    #[allow(clippy::unnecessary_wraps)]
    fn tiny(_: &std::path::Path) -> std::io::Result<u64> {
        Ok(1 << 20)
    }
    let fx = Fixture::new();
    let hub = FakeHub::start().await;
    let body = content(10, 1);
    let m = hf("x", "org/x", &[("a", &body)]);
    let store = fx
        .builder()
        .endpoint(hub.endpoint())
        .free_space(tiny)
        .finish()
        .unwrap();
    match store.ensure(&m, &Fetch::default()).await.unwrap_err() {
        mbr_models::ModelsError::InsufficientSpace { needed, available } => {
            assert_eq!(available, 1 << 20);
            assert_eq!(needed, 10 + mbr_models::SPACE_MARGIN);
        }
        e => panic!("{e}"),
    }
    assert!(hub.api.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn progress_reaches_the_total_in_order() {
    let fx = Fixture::new();
    let hub = FakeHub::start().await;
    let (a, b) = (content(3000, 1), content(9000, 2));
    hub.serve("org/p", REV, "a", &a, true).await;
    hub.serve("org/p", REV, "b", &b, true).await;
    let m = hf("p", "org/p", &[("a", &a), ("b", &b)]);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let s = Arc::clone(&seen);
    let fetch = Fetch::default().progress(move |p| s.lock().unwrap().push(p.clone()));
    store(&fx, &hub).ensure(&m, &fetch).await.unwrap();
    let seen = std::mem::take(&mut *seen.lock().unwrap());
    assert_eq!(seen.first().unwrap().phase, Phase::Checking);
    let last = seen.last().unwrap();
    assert_eq!(
        (last.phase, last.done, last.total),
        (Phase::Done, 12_000, 12_000)
    );
    assert!(seen.windows(2).all(|w| w[0].done <= w[1].done));
    assert!(
        seen.iter()
            .any(|p| p.phase == Phase::Verifying && p.file == "b")
    );
}

#[tokio::test]
async fn url_sources_download_without_the_hub() {
    let fx = Fixture::new();
    let hub = FakeHub::start().await;
    let font = content(500, 8);
    Mock::given(method("GET"))
        .and(path("/fonts/inter.ttf"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(font.clone()))
        .mount(&hub.cdn)
        .await;
    let mut m = common::local("inter", &[("inter.ttf", &font)]);
    m.source = Source::Url;
    m.kind = mbr_models::Kind::Asset;
    m.files[0].url = Some(format!("{}/fonts/inter.ttf", hub.cdn.uri()));
    m.fill_revision();
    m.validate().unwrap();
    let inst = store(&fx, &hub)
        .ensure(&m, &Fetch::default())
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(inst.file("inter.ttf").unwrap()).unwrap(),
        font
    );
    assert!(
        fx.hub
            .join("models--local--inter/blobs")
            .join(sha(&font))
            .is_file()
    );
    assert!(hub.api.received_requests().await.unwrap().is_empty());

    m.files[0].url = Some("http://example.com/inter.ttf".into());
    assert_eq!(m.validate().unwrap_err().code(), "bad_manifest");
}

#[tokio::test]
async fn pin_reads_the_tree_and_hashes_small_files() {
    let fx = Fixture::new();
    let hub = FakeHub::start().await;
    let config = br#"{"a":1}"#.to_vec();
    let big = content(20_000, 3);
    Mock::given(path("/api/models/org/tiny/revision/main"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"sha": REV})))
        .mount(&hub.api)
        .await;
    Mock::given(path(format!("/api/models/org/tiny/tree/{REV}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {"type": "directory", "oid": "x", "size": 0, "path": "vae"},
            {"type": "file", "oid": "1".repeat(40), "size": config.len(), "path": "vae/config.json"},
            {"type": "file", "oid": "2".repeat(40), "size": big.len(), "path": "vae/w.safetensors",
             "lfs": {"oid": sha(&big), "size": big.len(), "pointerSize": 130}},
            {"type": "file", "oid": "3".repeat(40), "size": 5, "path": "README.md"},
        ])))
        .mount(&hub.api)
        .await;
    hub.serve("org/tiny", REV, "vae/config.json", &config, true)
        .await;
    let store = store(&fx, &hub);
    let m = Manifest::pin(&store, "org/tiny", "main", "tiny", &["vae/*"])
        .await
        .unwrap();
    assert_eq!(m.revision, REV);
    assert_eq!(m.branch.as_deref(), Some("main"));
    assert_eq!(m.files.len(), 2);
    let c = m.file("vae/config.json").unwrap();
    assert_eq!(
        (c.sha256.as_str(), c.etag.as_deref()),
        (sha(&config).as_str(), Some("1".repeat(40).as_str()))
    );
    let w = m.file("vae/w.safetensors").unwrap();
    assert_eq!(w.etag.as_deref(), Some(sha(&big).as_str()));
    assert!(
        hub.cdn_requests(&big).await.is_empty(),
        "LFS files are not downloaded to pin"
    );

    let offline = fx.builder().offline(true).finish().unwrap();
    assert_eq!(
        Manifest::pin(&offline, "org/tiny", "main", "tiny", &[])
            .await
            .unwrap_err()
            .code(),
        "offline"
    );
}
