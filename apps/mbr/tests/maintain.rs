//! Contract `mbr-cli.md`: `sync` and `upgrade` on a generated project, offline, against fake
//! toolchain binaries.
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
    fn new(node: &str, pnpm: &str) -> Self {
        let reply = |name: &str, text: &str| {
            FakeBin::new(name)
                .unwrap()
                .reply_on(&["--version"], text, 0)
                .unwrap()
        };
        Self {
            bins: vec![
                reply("rustc", "rustc 1.99.1 (aaaaaaaaa 2026-10-29)"),
                reply("cargo", "cargo 1.99.1 (bbbbbbbbb 2026-10-20)"),
                reply("node", node),
                reply("pnpm", pnpm),
            ],
            home: tempfile::tempdir().unwrap(),
        }
    }

    fn mbr(&self, args: &[&str]) -> Output {
        let mut dirs: Vec<PathBuf> = self.bins.iter().map(|b| b.dir().to_path_buf()).collect();
        dirs.extend(["/usr/bin".into(), "/bin".into()]);
        let path = std::env::join_paths(dirs).unwrap().into_string().unwrap();
        std::process::Command::new(env!("CARGO_BIN_EXE_mbr"))
            .args(args)
            .env_clear()
            .env("PATH", path)
            .env("HOME", self.home.path())
            .env("XDG_CACHE_HOME", self.home.path().join("cache"))
            .output()
            .unwrap()
    }

    /// Run `args` and return stdout, failing the test on a non-zero exit.
    fn ok(&self, args: &[&str]) -> String {
        let out = self.mbr(args);
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(
            out.status.success(),
            "mbr {args:?}\n{stdout}\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        stdout
    }
}

fn generate(tc: &Toolchain, dir: &Path, with: &str) {
    let source = format!("path={REPO}");
    tc.ok(&[
        "new",
        "roanoke",
        "--dir",
        dir.to_str().unwrap(),
        "--kind",
        "service",
        "--with",
        with,
        "--offline",
        "--mbr-source",
        &source,
        "--date",
        "2026-11-06",
    ]);
}

#[test]
fn sync_on_a_fresh_project_has_zero_changes() {
    let tc = Toolchain::new("v24.11.0", "12.4.2");
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("roanoke");
    generate(&tc, &dir, "otel");
    let stdout = tc.ok(&["sync", "--dir", dir.to_str().unwrap()]);
    assert_eq!(stdout.trim(), "0 changes");
}

#[test]
fn upgrade_proposes_the_system_node_and_pnpm_then_applies() {
    let old = Toolchain::new("v24.11.0", "11.28.11");
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("roanoke");
    generate(&old, &dir, "web");
    let package = std::fs::read_to_string(dir.join("package.json")).unwrap();
    assert!(package.contains("\"node\": \">=24\""), "{package}");

    let new = Toolchain::new("v26.1.0", "12.4.2");
    let d = dir.to_str().unwrap();
    let stdout = new.ok(&["upgrade", "--dir", d, "--offline"]);
    for line in [
        "--- a/package.json",
        "+++ b/package.json",
        "-    \"node\": \">=24\"",
        "+    \"node\": \">=26\"",
        "-  \"packageManager\": \"pnpm@11.28.11\",",
        "+  \"packageManager\": \"pnpm@12.4.2\",",
        "(run with --apply)",
    ] {
        assert!(stdout.contains(line), "missing {line:?} in\n{stdout}");
    }
    assert_eq!(
        std::fs::read_to_string(dir.join("package.json")).unwrap(),
        package
    );

    let stdout = new.ok(&["upgrade", "--dir", d, "--offline", "--apply"]);
    assert!(stdout.contains("next: mbr sync --apply"), "{stdout}");
    let upgraded = std::fs::read_to_string(dir.join("package.json")).unwrap();
    assert!(upgraded.contains("\"node\": \">=26\""), "{upgraded}");
    assert!(
        upgraded.contains("\"packageManager\": \"pnpm@12.4.2\""),
        "{upgraded}"
    );
    let stdout = new.ok(&["upgrade", "--dir", d, "--offline"]);
    assert!(stdout.contains("already up to date"), "{stdout}");
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let dest = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &dest);
        } else {
            std::fs::copy(entry.path(), dest).unwrap();
        }
    }
}

#[test]
fn sync_with_newer_templates_reports_a_locally_edited_makefile_as_conflict() {
    let tc = Toolchain::new("v24.11.0", "12.4.2");
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("roanoke");
    generate(&tc, &dir, "otel");

    let templates = tmp.path().join("templates");
    copy_dir(
        &Path::new(REPO).join("crates/mbr-gen/templates"),
        &templates,
    );
    let set = templates.join("set.toml");
    let text = std::fs::read_to_string(&set).unwrap();
    let current: u32 = text
        .lines()
        .find_map(|l| l.strip_prefix("revision = "))
        .and_then(|v| v.trim().parse().ok())
        .expect("set.toml has a revision");
    let bumped = text.replacen(
        &format!("revision = {current}\n"),
        &format!("revision = {}\n", current + 1),
        1,
    );
    std::fs::write(&set, bumped).unwrap();
    let makefile_j2 = templates.join("common/Makefile.j2");
    let mut tpl = std::fs::read_to_string(&makefile_j2).unwrap();
    tpl.push_str("\n# template revision N+1\n");
    std::fs::write(&makefile_j2, tpl).unwrap();

    let makefile = dir.join("Makefile");
    let mut local = std::fs::read_to_string(&makefile).unwrap();
    local.push_str("\n# a local target\n");
    std::fs::write(&makefile, local).unwrap();

    let d = dir.to_str().unwrap();
    let t = templates.to_str().unwrap();
    let stdout = tc.ok(&["sync", "--dir", d, "--templates", t]);
    assert!(stdout.contains("conflict  Makefile"), "{stdout}");
    assert!(stdout.contains("changes (run with --apply)"), "{stdout}");

    let before = std::fs::read_to_string(&makefile).unwrap();
    let stdout = tc.ok(&["sync", "--dir", d, "--templates", t, "--apply"]);
    assert!(stdout.contains("kept Makefile"), "{stdout}");
    assert_eq!(std::fs::read_to_string(&makefile).unwrap(), before);
}
