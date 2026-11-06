//! Contract `mbr-cli.md`: `mbr new` against fake toolchain binaries, offline.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::process::Output;

use mbr_mcp_testkit::FakeBin;

const REPO: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

struct Toolchain {
    bins: Vec<FakeBin>,
    home: tempfile::TempDir,
}

impl Toolchain {
    fn new(node: &str) -> Self {
        let bins = vec![
            FakeBin::new("rustc")
                .unwrap()
                .reply_on(&["--version"], "rustc 1.99.1 (aaaaaaaaa 2026-10-29)", 0)
                .unwrap(),
            FakeBin::new("cargo")
                .unwrap()
                .reply_on(&["--version"], "cargo 1.99.1 (bbbbbbbbb 2026-10-20)", 0)
                .unwrap(),
            FakeBin::new("node")
                .unwrap()
                .reply_on(&["--version"], node, 0)
                .unwrap(),
            FakeBin::new("pnpm")
                .unwrap()
                .reply_on(&["--version"], "12.4.2", 0)
                .unwrap(),
        ];
        Self {
            bins,
            home: tempfile::tempdir().unwrap(),
        }
    }

    fn path(&self) -> String {
        let mut dirs: Vec<PathBuf> = self.bins.iter().map(|b| b.dir().to_path_buf()).collect();
        dirs.extend(["/usr/bin".into(), "/bin".into()]);
        let path = std::env::join_paths(dirs).unwrap().into_string().unwrap();
        for b in &self.bins {
            b.assert_resolves(&path);
        }
        path
    }

    fn mbr(&self, args: &[&str]) -> Output {
        std::process::Command::new(env!("CARGO_BIN_EXE_mbr"))
            .args(args)
            .env_clear()
            .env("PATH", self.path())
            .env("HOME", self.home.path())
            .env("XDG_CACHE_HOME", self.home.path().join("cache"))
            .output()
            .unwrap()
    }
}

fn new_args<'a>(dir: &'a str, source: &'a str, extra: &[&'a str]) -> Vec<&'a str> {
    let mut v = vec![
        "new",
        "roanoke",
        "--dir",
        dir,
        "--kind",
        "service",
        "--offline",
        "--mbr-source",
        source,
        "--date",
        "2026-11-06",
    ];
    v.extend_from_slice(extra);
    v
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn is_empty(dir: &Path) -> bool {
    !dir.exists() || std::fs::read_dir(dir).unwrap().next().is_none()
}

#[test]
fn dry_run_prints_the_plan_and_writes_nothing() {
    let tc = Toolchain::new("v24.11.0");
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("roanoke");
    let source = format!("path={REPO}");
    let out = tc.mbr(&new_args(dir.to_str().unwrap(), &source, &["--dry-run"]));
    let stdout = text(&out.stdout);
    assert!(out.status.success(), "{stdout}\n{}", text(&out.stderr));
    assert!(stdout.contains("create  Cargo.toml"), "{stdout}");
    assert!(stdout.contains("apps/roanoke/src/main.rs"), "{stdout}");
    assert!(stdout.contains("toolchain: rust 1.99.1"), "{stdout}");
    assert!(is_empty(&dir));
}

#[test]
fn new_writes_files_then_refuses_a_second_run() {
    let tc = Toolchain::new("v24.11.0");
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("roanoke");
    let source = format!("path={REPO}");
    let args = new_args(dir.to_str().unwrap(), &source, &[]);

    let out = tc.mbr(&args);
    let stdout = text(&out.stdout);
    assert!(out.status.success(), "{stdout}\n{}", text(&out.stderr));
    assert!(dir.join("Cargo.toml").is_file());
    assert!(dir.join("crates/roanoke-core/src/lib.rs").is_file());
    assert!(dir.join("mbr.toml").is_file());
    assert!(!dir.join("rust-toolchain.toml").exists());
    let last = stdout.lines().last().unwrap();
    assert!(last.starts_with("next: cd "), "{stdout}");
    let cargo = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    assert!(cargo.contains("rust-version = \"1.99.1\""), "{cargo}");

    let again = tc.mbr(&args);
    assert_eq!(again.status.code(), Some(1));
    let stderr = text(&again.stderr);
    assert!(
        stderr.contains("refusing") && stderr.contains("not empty"),
        "{stderr}"
    );
}

#[test]
fn strict_with_a_non_lts_node_exits_3() {
    let tc = Toolchain::new("v25.2.0");
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("roanoke");
    let source = format!("path={REPO}");
    let mut args = new_args(dir.to_str().unwrap(), &source, &["--strict"]);
    args[5] = "web";
    let out = tc.mbr(&args);
    assert_eq!(
        out.status.code(),
        Some(3),
        "{}\n{}",
        text(&out.stdout),
        text(&out.stderr)
    );
    assert!(is_empty(&dir));
}

#[test]
fn an_invalid_name_fails_before_any_write() {
    let tc = Toolchain::new("v24.11.0");
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("x");
    let source = format!("path={REPO}");
    let mut args = new_args(dir.to_str().unwrap(), &source, &[]);
    args[1] = "Not-Valid";
    let out = tc.mbr(&args);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("invalid project name"));
    assert!(is_empty(&dir));
}

#[test]
fn a_bad_flag_is_a_usage_error() {
    let tc = Toolchain::new("v24.11.0");
    let out = tc.mbr(&["new", "roanoke", "--kind", "spaceship"]);
    assert_eq!(out.status.code(), Some(2));
}
