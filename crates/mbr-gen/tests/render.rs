//! Renders of the embedded set against committed snapshots (`tests/snapshots/<case>/`).
//! Bless with `MBR_UPDATE_SNAPSHOTS=1 cargo test -p mbr-gen --test render`, then read the diff.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use mbr_gen::{Capability as C, Kind, ProjectSpec, Rendered, TemplateSet, render};

fn cases() -> Vec<(&'static str, ProjectSpec)> {
    vec![
        ("service", common::spec(Kind::Service, &[])),
        (
            "service-full",
            common::spec(
                Kind::Service,
                &[
                    C::Postgres,
                    C::Nats,
                    C::Auth,
                    C::Web,
                    C::K8s,
                    C::Otel,
                    C::Graphql,
                    C::Flags,
                ],
            ),
        ),
        ("lib", common::spec(Kind::Lib, &[])),
        ("cli", common::spec(Kind::Cli, &[])),
        ("operator", common::spec(Kind::Operator, &[])),
        ("mcp", common::spec(Kind::Mcp, &[])),
        ("web", common::spec(Kind::Web, &[])),
    ]
}

fn files(spec: &ProjectSpec) -> BTreeMap<String, String> {
    let set = TemplateSet::embedded().unwrap();
    render(&set, spec)
        .unwrap()
        .into_iter()
        .map(|Rendered { dest, bytes, .. }| (dest, String::from_utf8(bytes).unwrap()))
        .collect()
}

fn snapshot_dir(case: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/snapshots")
        .join(case)
}

fn read_tree(root: &Path) -> BTreeMap<String, String> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries {
            let path = e.unwrap().path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let rel = path.strip_prefix(root).unwrap().to_string_lossy();
                out.insert(
                    rel.replace('\\', "/"),
                    std::fs::read_to_string(&path).unwrap(),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

#[test]
fn renders_match_snapshots() {
    let bless = std::env::var_os("MBR_UPDATE_SNAPSHOTS").is_some();
    for (case, spec) in cases() {
        let got = files(&spec);
        let dir = snapshot_dir(case);
        if bless {
            let _ = std::fs::remove_dir_all(&dir);
            for (path, text) in &got {
                let p = dir.join(path);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, text).unwrap();
            }
            continue;
        }
        let want = read_tree(&dir);
        let got_paths: Vec<_> = got.keys().collect();
        let want_paths: Vec<_> = want.keys().collect();
        assert_eq!(got_paths, want_paths, "{case}: file list changed");
        for (path, text) in &got {
            assert!(
                &want[path] == text,
                "{case}/{path} differs from its snapshot (MBR_UPDATE_SNAPSHOTS=1 to bless)"
            );
        }
    }
}

#[test]
fn rendering_is_deterministic() {
    for (case, spec) in cases() {
        assert_eq!(files(&spec), files(&spec), "{case}");
    }
}

#[test]
fn conventions_hold_in_every_render() {
    for (case, spec) in cases() {
        let f = files(&spec);
        let cargo = &f["Cargo.toml"];
        assert!(cargo.contains("edition = \"2024\""), "{case}");
        assert!(cargo.contains("rust-version = \"1.99.1\""), "{case}");
        assert!(!f.contains_key("rust-toolchain.toml"), "{case}");
        assert!(
            f["Makefile"]
                .lines()
                .any(|l| l.starts_with("build:") && l.contains("gc")),
            "{case}: build must depend on gc"
        );
        if let Some(compose) = f.get("compose.yaml") {
            let images = compose.matches("image:").count();
            let restarts = compose.matches("restart: ${RESTART_POLICY:-no}").count();
            assert_eq!(
                images, restarts,
                "{case}: every service needs the restart policy"
            );
            let restart_lines: Vec<_> = compose
                .lines()
                .map(str::trim)
                .filter(|l| l.starts_with("restart:"))
                .collect();
            assert!(
                restart_lines
                    .iter()
                    .all(|l| *l == "restart: ${RESTART_POLICY:-no}"),
                "{case}: {restart_lines:?}"
            );
        }
        if let Some(docker) = f.get("Dockerfile") {
            assert!(docker.contains("cargo chef prepare"), "{case}");
            assert!(docker.contains("cargo chef cook"), "{case}");
            assert!(!docker.contains("rust-embed"), "{case}");
        }
        if let Some(pkg) = f.get("package.json") {
            assert!(
                pkg.contains("\"packageManager\": \"pnpm@12.4.2\""),
                "{case}"
            );
            assert!(pkg.contains("\"node\": \">=26\""), "{case}");
        }
    }
}

#[test]
fn pin_toolchain_writes_rust_toolchain_toml() {
    let mut spec = common::spec(Kind::Lib, &[]);
    spec.pin_toolchain = true;
    let f = files(&spec);
    assert!(f["rust-toolchain.toml"].contains("1.99.1"));
}

#[test]
fn compose_only_when_a_service_needs_it() {
    assert!(!files(&common::spec(Kind::Service, &[])).contains_key("compose.yaml"));
    assert!(files(&common::spec(Kind::Service, &[C::Postgres])).contains_key("compose.yaml"));
}
