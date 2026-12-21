//! Behavioural tests for `xtask llms`, run against `tests/fixture_workspace`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixture_workspace")
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn scratch() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    copy_dir(&fixture(), dir.path());
    dir
}

fn xtask(root: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg("llms")
        .arg("--root")
        .arg(root)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn renders_index_in_sorted_groups_and_excludes_unpublished() {
    let dir = scratch();
    let out = xtask(dir.path(), &[]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let index = fs::read_to_string(dir.path().join("llms.txt")).unwrap();
    assert!(index.starts_with("# mbround18-shared\n\n> "));
    assert!(
        index.contains(
            "\nBase URL: https://raw.githubusercontent.com/mbround18/mbround18-shared/main/\n"
        ),
        "links resolve to raw markdown wherever the file is fetched from"
    );
    let head = index.split("\n## ").next().unwrap();
    assert!(
        head.contains("tag = "),
        "the summary says how to depend on a crate"
    );
    assert!(
        head.contains("When not to use"),
        "the summary names the fragment sections"
    );
    assert!(index.contains("## Crates\n- [mbr-alpha](crates/mbr-alpha/llms.md): Alpha stores things. Features: `postgres`, `redis`.\n"));
    assert!(
        !index.contains("mbr-beta"),
        "publish = false members are excluded"
    );
    assert!(index.contains("## Packages\n- [@mbround18/contracts](packages/contracts/llms.md): Contracts exposes generated TypeScript types.\n"));
    assert!(index.contains("- [demo](apps/demo/llms.md): Demo wires alpha into a binary.\n"));
    assert!(index.contains("## Full reference\n- [llms-full.txt](llms-full.txt)\n"));
}

#[test]
fn renders_full_reference_with_demoted_headings() {
    let dir = scratch();
    xtask(dir.path(), &[]);
    let full = fs::read_to_string(dir.path().join("llms-full.txt")).unwrap();
    assert!(full.starts_with("# mbround18-shared — full reference\n"));
    assert!(full.contains("\n## mbr-alpha (0.3.0)\n"));
    assert!(full.contains("\n### Purpose\nAlpha stores things."));
    assert!(full.contains("\n### Wiring example\n```rust\n"));
    assert!(
        !full.contains("\n## Purpose\n"),
        "fragment headings are demoted one level"
    );
}

#[test]
fn output_is_byte_stable() {
    let dir = scratch();
    xtask(dir.path(), &[]);
    let a = fs::read(dir.path().join("llms.txt")).unwrap();
    let b = fs::read(dir.path().join("llms-full.txt")).unwrap();
    xtask(dir.path(), &[]);
    assert_eq!(a, fs::read(dir.path().join("llms.txt")).unwrap());
    assert_eq!(b, fs::read(dir.path().join("llms-full.txt")).unwrap());
}

#[test]
fn check_passes_when_fresh_and_fails_on_drift() {
    let dir = scratch();
    xtask(dir.path(), &[]);
    assert!(xtask(dir.path(), &["--check"]).status.success());

    fs::write(dir.path().join("llms.txt"), "stale\n").unwrap();
    let out = xtask(dir.path(), &["--check"]);
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("llms.txt"), "names the stale file: {err}");
    assert!(
        err.contains("make llms"),
        "tells the reader how to fix it: {err}"
    );
}

#[test]
fn check_fails_when_generated_files_are_missing() {
    let dir = scratch();
    let out = xtask(dir.path(), &["--check"]);
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn missing_fragment_for_publishable_crate_is_an_error() {
    let dir = scratch();
    fs::remove_file(dir.path().join("crates/mbr-alpha/llms.md")).unwrap();
    let out = xtask(dir.path(), &[]);
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("mbr-alpha") && err.contains("llms.md"),
        "{err}"
    );
}

#[test]
fn misordered_heading_is_an_error_naming_crate_and_heading() {
    let dir = scratch();
    let path = dir.path().join("crates/mbr-alpha/llms.md");
    let text = fs::read_to_string(&path)
        .unwrap()
        .replace("## Environment", "## Env");
    fs::write(&path, text).unwrap();
    let out = xtask(dir.path(), &[]);
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("mbr-alpha") && err.contains("Environment"),
        "{err}"
    );
}

#[test]
fn wiring_example_without_code_fence_is_an_error() {
    let dir = scratch();
    let path = dir.path().join("crates/mbr-alpha/llms.md");
    let text = fs::read_to_string(&path).unwrap().replace(
        "```rust\nlet store = mbr_alpha::Store::connect(cfg).await?;\n```",
        "just call connect",
    );
    fs::write(&path, text).unwrap();
    let out = xtask(dir.path(), &[]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("Wiring example"));
}

#[test]
fn unmentioned_cargo_feature_is_a_warning_not_an_error() {
    let dir = scratch();
    let path = dir.path().join("crates/mbr-alpha/llms.md");
    let text = fs::read_to_string(&path)
        .unwrap()
        .replace("- `redis`: Redis adapter.\n", "");
    fs::write(&path, text).unwrap();
    let out = xtask(dir.path(), &[]);
    assert!(out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("warning") && err.contains("redis"), "{err}");
}

#[test]
fn pnpm_apps_with_a_fragment_are_listed_under_apps() {
    let dir = scratch();
    let out = xtask(dir.path(), &[]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let index = fs::read_to_string(dir.path().join("llms.txt")).unwrap();
    assert!(index.contains(
        "## Apps (reference wiring)\n- [@mbround18/web-demo](apps/web/llms.md): Web demo wires the packages into a Vite app.\n- [demo](apps/demo/llms.md): Demo wires alpha into a binary.\n"
    ), "{index}");
    assert!(
        !index.contains("silent-web"),
        "apps without llms.md are skipped"
    );
}
