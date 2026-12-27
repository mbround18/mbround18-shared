//! Behavioural tests for `xtask changelog`.
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

const BEFORE: &str = "# Changelog\n\n## [Unreleased]\n\nSee changelog.d.\n\n## [0.1.0] - 2026-01-01\n\n### Added\n\n- Old.\n";

fn repo(entries: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("CHANGELOG.md"), BEFORE).unwrap();
    fs::create_dir(dir.path().join("changelog.d")).unwrap();
    fs::write(dir.path().join("changelog.d/README.md"), "How to.\n").unwrap();
    for (name, text) in entries {
        fs::write(dir.path().join("changelog.d").join(name), text).unwrap();
    }
    dir
}

fn changelog(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["changelog", "--root"])
        .arg(root)
        .args(args)
        .output()
        .unwrap()
}

const RELEASE: [&str; 4] = ["--release", "0.2.0", "--date", "2026-02-03"];

#[test]
fn a_release_gathers_the_files_by_heading_and_removes_them() {
    let dir = repo(&[
        (
            "002-b.md",
            "### Fixed\n\n- B fix.\n\n### Added\n\n- B.\n  More on B.\n",
        ),
        ("001-a.md", "### Added\n\n- A.\n"),
    ]);
    let out = changelog(dir.path(), &RELEASE);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("CHANGELOG.md")).unwrap(),
        "# Changelog\n\n## [Unreleased]\n\nSee changelog.d.\n\n## [0.2.0] - 2026-02-03\n\n### Added\n\n- A.\n- B.\n  More on B.\n\n### Fixed\n\n- B fix.\n\n## [0.1.0] - 2026-01-01\n\n### Added\n\n- Old.\n"
    );
    let left: Vec<_> = fs::read_dir(dir.path().join("changelog.d"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(left, ["README.md"]);
    assert!(
        !changelog(dir.path(), &RELEASE).status.success(),
        "released twice"
    );
}

#[test]
fn a_preview_prints_the_entries_and_changes_nothing() {
    let dir = repo(&[("001-a.md", "### Added\n\n- A.\n")]);
    let out = changelog(dir.path(), &[]);
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "### Added\n\n- A.\n\n"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("CHANGELOG.md")).unwrap(),
        BEFORE
    );
    assert!(dir.path().join("changelog.d/001-a.md").exists());
}

#[test]
fn a_bad_file_is_named_and_nothing_is_released() {
    for (text, why) in [
        ("- A.\n", "must start with a heading"),
        ("### New\n\n- A.\n", "`New` is not one of"),
        ("### Added\n\nA.\n", "expected"),
        ("### Added\n", "no entries"),
        ("### Added\n\n### Fixed\n\n- A.\n", "no entries under it"),
        ("", "no entries"),
    ] {
        let dir = repo(&[("001-ok.md", "### Added\n\n- Ok.\n"), ("002-bad.md", text)]);
        let out = changelog(dir.path(), &RELEASE);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{text:?} was accepted");
        assert!(
            err.contains("002-bad.md") && err.contains(why),
            "{text:?}: {err}"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("CHANGELOG.md")).unwrap(),
            BEFORE
        );
        assert!(dir.path().join("changelog.d/001-ok.md").exists());
    }
}

#[test]
fn entries_written_under_unreleased_are_refused() {
    let dir = repo(&[]);
    let text = BEFORE.replace("See changelog.d.", "### Added\n\n- Stray.");
    fs::write(dir.path().join("CHANGELOG.md"), text).unwrap();
    let out = changelog(dir.path(), &[]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("changelog.d/"));
}

/// Keeps a bad entry from reaching a release: CI runs this with the other tests.
#[test]
fn this_repository_has_a_valid_changelog() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = changelog(&root, &[]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
