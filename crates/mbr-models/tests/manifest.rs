//! Manifests: TOML round trips and the data model's rules.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{REV, content, hf, local};
use mbr_models::{Adapter, Converter, Derived, Kind, Manifest, ModelFile, Source};

#[test]
fn round_trips_every_kind() {
    let a = content(10, 1);
    let mut model = hf(
        "tiny",
        "org/tiny",
        &[("config.json", &a), ("w/model.safetensors", &a)],
    );
    model.license = Some("apache-2.0".into());
    let mut derived = local("tiny-bf16", &[("w.safetensors", &a)]);
    derived.kind = Kind::Derived;
    derived.derived = Some(Derived {
        from: vec![common::sha(&a)],
        converter: Converter::new("mbr-imagegen/bf16", "1"),
    });
    let mut adapter = local("detail", &[("lora.safetensors", &a)]);
    adapter.kind = Kind::Adapter;
    adapter.adapter = Some(Adapter {
        base: Some("org/tiny".into()),
        strength: Some(0.8),
        triggers: vec!["sketch".into()],
        ..Adapter::default()
    });
    let mut asset = local("font", &[("font.ttf", &a)]);
    asset.kind = Kind::Asset;
    for m in [model, derived, adapter, asset] {
        let text = m.to_toml().unwrap();
        assert_eq!(Manifest::from_toml(&text).unwrap(), m, "{text}");
    }
}

#[test]
fn local_revision_is_filled_in() {
    let text = format!(
        "name = \"font\"\nkind = \"asset\"\n[source]\ntype = \"local\"\n[[file]]\npath = \"f.ttf\"\nsize = 3\nsha256 = \"{}\"\n",
        "a".repeat(64)
    );
    let m = Manifest::from_toml(&text).unwrap();
    assert_eq!(m.revision, Manifest::local_revision(&m.files));
    assert_eq!(m.repo_folder(), "models--local--font");
}

fn refused(m: &Manifest) -> String {
    let e = m.validate().unwrap_err();
    assert_eq!(e.code(), "bad_manifest");
    e.to_string()
}

#[test]
fn rules() {
    let a = content(4, 2);
    let good = hf("tiny", "org/tiny", &[("a.json", &a)]);
    good.validate().unwrap();

    for name in ["", "Tiny", "-x", &"x".repeat(65), "a b"] {
        let mut m = good.clone();
        m.name = name.into();
        refused(&m);
    }
    let mut m = good.clone();
    m.revision = "main".into();
    assert!(refused(&m).contains("revision"));
    let mut m = good.clone();
    m.files.clear();
    refused(&m);
    let mut m = good.clone();
    m.files.push(m.files[0].clone());
    assert!(refused(&m).contains("twice"));
    for path in ["../a", "/a", "a//b", "a/./b"] {
        let mut m = good.clone();
        m.files[0].path = path.into();
        refused(&m);
    }
    let mut m = good.clone();
    m.files[0].sha256 = "ABC".into();
    refused(&m);
    let mut m = good.clone();
    m.source = Source::Huggingface {
        repo: "noslash".into(),
    };
    refused(&m);
    let mut m = good.clone();
    m.branch = Some("refs/pr/1".into());
    refused(&m);

    // url sources need https urls; others none.
    let mut m = local("asset", &[("f", &a)]);
    m.source = Source::Url;
    m.fill_revision();
    refused(&m);
    m.files[0].url = Some("http://example.com/f".into());
    refused(&m);
    m.files[0].url = Some("http://localhost.example.com/f".into());
    refused(&m);
    m.files[0].url = Some("http://127.0.0.1:8080/f".into());
    m.validate().unwrap();
    m.files[0].url = Some("https://example.com/f".into());
    m.validate().unwrap();
    let mut m = good;
    m.files[0].url = Some("https://example.com/f".into());
    refused(&m);

    // A local revision must match its files.
    let mut m = local("x", &[("f", &a)]);
    m.files.push(ModelFile::new("g", 1, "0".repeat(64)));
    assert!(refused(&m).contains("file list"));

    // Kind details.
    let mut m = local("x", &[("f", &a)]);
    m.kind = Kind::Derived;
    refused(&m);
    m.derived = Some(Derived {
        from: vec![],
        converter: Converter::new("c", "1"),
    });
    refused(&m);
    let mut m = local("x", &[("f", &a)]);
    m.derived = Some(Derived {
        from: vec![REV.repeat(2)[..64].into()],
        converter: Converter::new("c", "1"),
    });
    refused(&m);
    let mut m = local("x", &[("f", &a)]);
    m.kind = Kind::Adapter;
    refused(&m);
    m.adapter = Some(Adapter {
        strength: Some(2.5),
        ..Adapter::default()
    });
    refused(&m);
}

#[test]
fn unknown_fields_are_refused() {
    let text = format!(
        "name = \"font\"\nkind = \"asset\"\ncolour = \"red\"\n[source]\ntype = \"local\"\n[[file]]\npath = \"f\"\nsize = 1\nsha256 = \"{}\"\n",
        "a".repeat(64)
    );
    assert_eq!(
        Manifest::from_toml(&text).unwrap_err().code(),
        "bad_manifest"
    );
}
