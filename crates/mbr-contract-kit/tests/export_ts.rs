//! `export_ts`: one file per type, barrel, constants, stale cleanup, and the guards.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::PathBuf;

use mbr_contract_kit::{Error, ExportConfig, export_ts};
use serde_json::json;
use ts_rs::TS;

#[derive(TS)]
#[allow(dead_code)]
struct Inner {
    id: u64,
}

#[derive(TS)]
#[allow(dead_code)]
struct Outer {
    inner: Inner,
    count: i64,
    tags: Vec<String>,
}

#[derive(TS)]
#[allow(dead_code)]
struct Lonely {
    on: bool,
}

mod a {
    #[derive(ts_rs::TS)]
    #[ts(rename = "Dup")]
    #[allow(dead_code)]
    pub(crate) struct One {
        pub(crate) x: bool,
    }
}
mod b {
    #[derive(ts_rs::TS)]
    #[ts(rename = "Dup")]
    #[allow(dead_code)]
    pub(crate) struct Two {
        pub(crate) y: bool,
    }
}

#[derive(TS)]
#[ts(rename = "index")]
#[allow(dead_code)]
struct Shadow {
    z: bool,
}

type Roots = (Outer, Lonely);

fn read(dir: &std::path::Path, f: &str) -> String {
    fs::read_to_string(dir.join(f)).unwrap()
}

#[test]
fn writes_one_file_per_type_plus_index_and_constants() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = ExportConfig::new()
        .required(&["Outer", "Inner"])
        .constant("MAX_PAGE_SIZE", 100)
        .constant("COOKIE", "__Host-session")
        .constant("LIMITS", json!({ "b": 2, "a": [1, 2] }));
    let report = export_ts::<Roots>(dir.path(), &cfg).unwrap();

    let files: Vec<PathBuf> = [
        "Inner.ts",
        "Lonely.ts",
        "Outer.ts",
        "constants.ts",
        "index.ts",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    assert_eq!(report.files, files);
    assert_eq!(report.types, ["Inner", "Lonely", "Outer"]);

    let index = read(dir.path(), "index.ts");
    assert!(index.contains(
        "export type * from \"./Inner\";\nexport type * from \"./Lonely\";\nexport type * from \"./Outer\";\n"
    ));
    let constants = read(dir.path(), "constants.ts");
    assert!(constants.contains(
        "export const COOKIE = \"__Host-session\" as const;\n\
         export const LIMITS = { \"a\": [1, 2], \"b\": 2 } as const;\n\
         export const MAX_PAGE_SIZE = 100 as const;\n"
    ));
}

#[test]
fn large_integers_are_numbers_never_bigint() {
    let dir = tempfile::tempdir().unwrap();
    export_ts::<Outer>(dir.path(), &ExportConfig::new()).unwrap();
    for f in ["Inner.ts", "Outer.ts"] {
        let text = read(dir.path(), f);
        assert!(!text.contains("bigint"), "{f}: {text}");
    }
    assert!(read(dir.path(), "Inner.ts").contains("id: number"));
}

#[test]
fn stale_files_are_removed_and_other_files_kept() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("nested")).unwrap();
    fs::write(dir.path().join("Gone.ts"), "stale").unwrap();
    fs::write(dir.path().join("nested/Old.ts"), "stale").unwrap();
    fs::write(dir.path().join("README.md"), "keep").unwrap();
    export_ts::<Lonely>(dir.path(), &ExportConfig::new()).unwrap();
    assert!(!dir.path().join("Gone.ts").exists());
    assert!(!dir.path().join("nested/Old.ts").exists());
    assert!(dir.path().join("README.md").exists());
    assert!(dir.path().join("Lonely.ts").exists());
}

#[test]
fn output_is_byte_stable_across_runs() {
    let dir = tempfile::tempdir().unwrap();
    let run = || {
        export_ts::<Roots>(dir.path(), &ExportConfig::new().constant("A", 1)).unwrap();
        [
            "Inner.ts",
            "Outer.ts",
            "Lonely.ts",
            "index.ts",
            "constants.ts",
        ]
        .map(|f| read(dir.path(), f))
    };
    assert_eq!(run(), run());
}

#[test]
fn missing_required_names_are_reported_sorted() {
    let dir = tempfile::tempdir().unwrap();
    let err = export_ts::<Lonely>(
        dir.path(),
        &ExportConfig::new().required(&["Zed", "Lonely", "Alpha"]),
    )
    .unwrap_err();
    match err {
        Error::MissingRequired(names) => assert_eq!(names, ["Alpha", "Zed"]),
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn two_rust_types_with_one_ts_name_collide() {
    let dir = tempfile::tempdir().unwrap();
    let err = export_ts::<(a::One, b::Two)>(dir.path(), &ExportConfig::new()).unwrap_err();
    match err {
        Error::FileCollision { file, types } => {
            assert_eq!(file, PathBuf::from("Dup.ts"));
            assert!(types[0].ends_with("a::One"), "{types:?}");
            assert!(types[1].ends_with("b::Two"), "{types:?}");
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn a_type_named_index_collides_with_the_barrel() {
    let dir = tempfile::tempdir().unwrap();
    let err = export_ts::<Shadow>(dir.path(), &ExportConfig::new()).unwrap_err();
    assert!(matches!(err, Error::FileCollision { .. }), "{err:?}");
}

#[test]
fn invalid_or_duplicate_constant_names_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let bad = export_ts::<Lonely>(dir.path(), &ExportConfig::new().constant("not-ok", 1));
    assert!(matches!(bad, Err(Error::Ts(_))));
    let dup = export_ts::<Lonely>(
        dir.path(),
        &ExportConfig::new().constant("A", 1).constant("A", 2),
    );
    assert!(matches!(dup, Err(Error::Ts(_))));
}
