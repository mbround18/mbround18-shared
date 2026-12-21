//! Derived entries, adapters and assets.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{Fixture, content, local};
use mbr_models::{Converter, Import, Kind, Manifest, State, safetensors_metadata};

#[tokio::test]
async fn derived_entries_record_their_sources_and_go_orphaned() {
    let fx = Fixture::new();
    let store = fx.store();
    let w = content(100, 1);
    let model = local("tiny", &[("w.bin", &w)]);
    store
        .import(
            &model,
            fx.files_dir("model", &[("w.bin", &w)]),
            Import::Copy,
        )
        .await
        .unwrap();

    let half = content(50, 2);
    let out = fx.files_dir("converted", &[("w-bf16.bin", &half)]);
    let conv = Converter::new("mbr-imagegen/bf16", "1");
    let d = Manifest::derived_from_dir("tiny-bf16", conv.clone(), &[&model.files[0]], &out)
        .await
        .unwrap();
    assert_eq!(d.kind, Kind::Derived);
    assert_eq!(d.derived.as_ref().unwrap().from, vec![common::sha(&w)]);
    assert_eq!(d.repo_folder(), "models--local--tiny-bf16");
    store.import(&d, &out, Import::Link).await.unwrap();

    let listing = |name: &str| {
        store
            .list()
            .unwrap()
            .into_iter()
            .find(|l| l.name == name)
            .unwrap()
    };
    assert_eq!(listing("tiny-bf16").state, State::Ok);
    assert!(!listing("tiny-bf16").stale_against(&conv));
    assert!(listing("tiny-bf16").stale_against(&Converter::new("mbr-imagegen/bf16", "2")));

    store.remove(&model).unwrap();
    assert_eq!(
        listing("tiny-bf16").state,
        State::Orphaned { missing_sources: 1 }
    );
    store.open(&d).await.unwrap();
}

fn safetensors(meta: &serde_json::Value) -> Vec<u8> {
    let header = serde_json::json!({ "__metadata__": meta }).to_string();
    let mut out = (header.len() as u64).to_le_bytes().to_vec();
    out.extend_from_slice(header.as_bytes());
    out
}

#[tokio::test]
async fn adapters_read_their_metadata() {
    let fx = Fixture::new();
    let tags = serde_json::json!({"set": {"sketch": 9, "ink": 4, " pencil": 1}}).to_string();
    let bytes = safetensors(&serde_json::json!({
        "ss_base_model_version": "ltxv-13b",
        "ss_tag_frequency": tags,
        "modelspec.license": "openrail",
    }));
    let dir = fx.files_dir("lora", &[("detail.safetensors", &bytes)]);
    let m = Manifest::adapter_from_safetensors("detail", dir.join("detail.safetensors"))
        .await
        .unwrap();
    let a = m.adapter.as_ref().unwrap();
    assert_eq!(a.base.as_deref(), Some("ltxv-13b"));
    assert_eq!(a.triggers, ["sketch", "ink", "pencil"]);
    assert_eq!(m.license.as_deref(), Some("openrail"));
    let store = fx.store();
    store.import(&m, &dir, Import::Link).await.unwrap();
    assert_eq!(store.list().unwrap()[0].kind, Kind::Adapter);

    let bare = safetensors(&serde_json::json!({}));
    let dir = fx.files_dir("bare", &[("x.safetensors", &bare)]);
    let m = Manifest::adapter_from_safetensors("bare", dir.join("x.safetensors"))
        .await
        .unwrap();
    assert_eq!(m.adapter.unwrap().triggers, [] as [std::string::String; 0]);

    let mut huge = (200_000_000u64).to_le_bytes().to_vec();
    huge.extend_from_slice(b"{}");
    let dir = fx.files_dir("huge", &[("h.safetensors", &huge)]);
    assert_eq!(
        safetensors_metadata(&dir.join("h.safetensors"))
            .unwrap_err()
            .code(),
        "bad_manifest"
    );
}

#[tokio::test]
async fn assets_from_a_folder() {
    let fx = Fixture::new();
    let font = content(300, 9);
    let dir = fx.files_dir("fonts", &[("Inter/Inter.ttf", &font), ("LICENSE", b"OFL")]);
    let m = Manifest::from_dir("inter", Kind::Asset, &dir)
        .await
        .unwrap();
    assert_eq!(
        m.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(),
        ["Inter/Inter.ttf", "LICENSE"]
    );
    let store = fx.store();
    store.import(&m, &dir, Import::Copy).await.unwrap();
    let inst = store
        .open(&Manifest::from_toml(&m.to_toml().unwrap()).unwrap())
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(inst.file("Inter/Inter.ttf").unwrap()).unwrap(),
        font
    );
}
