//! T023: `migrate!("path")` embeds the fixtures; `migrations_build_script!()` prints exactly the
//! `rerun-if-changed` line (checked by re-running this binary with `--nocapture`).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_store_postgres::{Migrator, migrate, migrations_build_script};

static MIGRATOR: Migrator = migrate!("tests/migrations");

#[test]
fn migrate_macro_embeds_the_fixture_directory() {
    let versions: Vec<i64> = MIGRATOR.iter().map(|m| m.version).collect();
    assert_eq!(versions, vec![1, 2]);
    assert_eq!(MIGRATOR.iter().next().unwrap().description, "init");
}

/// Not a real test on its own: the child process run by `build_script_prints_one_line`.
#[test]
fn build_script_line_printer() {
    migrations_build_script!();
}

#[test]
fn build_script_prints_one_line() {
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["build_script_line_printer", "--exact", "--nocapture"])
        .output()
        .expect("re-run self");
    assert!(out.status.success());
    let stdout = String::from_utf8(out.stdout).unwrap();
    let cargo_lines: Vec<&str> = stdout.lines().filter(|l| l.starts_with("cargo:")).collect();
    assert_eq!(cargo_lines, vec!["cargo:rerun-if-changed=migrations"]);
}
