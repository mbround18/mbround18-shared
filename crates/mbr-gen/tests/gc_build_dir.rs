//! Behaviour of `scripts/gc-build-dir.sh` (spec 020) on fake target trees. The template copy is
//! byte-identical (`tests/shared_templates.rs`), so this covers generated projects too.
//! Needs `bash`, `find`, `du` and `flock`; skips with a note where `flock` is missing.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, SystemTime};

const STALE: &str = "aaaaaaaaaaaaaaaa";
const FRESH: &str = "bbbbbbbbbbbbbbbb";

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/gc-build-dir.sh")
}

fn have_flock() -> bool {
    let ok = Command::new("flock").arg("--version").output().is_ok();
    if !ok {
        eprintln!("flock not installed; skipping gc-build-dir behaviour test");
    }
    ok
}

/// A file of `kb` KiB, modified `days` days ago.
fn file(path: &Path, kb: usize, days: u64) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![b'x'; kb * 1024]).unwrap();
    let when = SystemTime::now() - Duration::from_secs(days * 86_400);
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(when)
        .unwrap();
}

/// `target/debug` with a cargo lock: crate `foo` has a stale and a fresh variant, crate `qux`
/// only a stale one, plus old-layout dirs and a 16-char name that is not hex.
fn tree() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let build = dir.path().join("target/debug/build");
    file(&dir.path().join("target/debug/.cargo-lock"), 0, 0);
    file(&build.join("foo").join(STALE).join("out/lib.rlib"), 64, 30);
    file(&build.join("foo").join(STALE).join("output"), 4, 30);
    file(&build.join("foo").join(FRESH).join("out/lib.rlib"), 64, 30);
    file(&build.join("foo").join(FRESH).join("output"), 4, 0);
    file(&build.join("qux").join(STALE).join("output"), 4, 30);
    file(&build.join("bar-0123456789abcdef/output"), 4, 30);
    fs::create_dir_all(build.join("baz-0123456789abcdef")).unwrap();
    file(&build.join("foo/gggggggggggggggg/output"), 4, 30);
    dir
}

fn run(root: &Path, args: &[&str]) -> Output {
    let out = Command::new("bash")
        .arg(script())
        .args(args)
        .current_dir(root)
        .env("GC_DAYS", "1")
        .env_remove("CARGO_TARGET_DIR")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "exit {:?}: {}",
        out.status,
        stdout(&out)
    );
    out
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn exists(root: &Path, rel: &str) -> bool {
    root.join("target/debug/build").join(rel).exists()
}

/// The MiB figure from `gc: <verb> N MiB in <dir>`.
fn mib(line: &str, verb: &str) -> u64 {
    let rest = line.split(&format!("gc: {verb} ")).nth(1).expect(line);
    rest.split(' ').next().unwrap().parse().unwrap()
}

#[test]
fn removes_only_stale_variants_and_reports_it() {
    if !have_flock() {
        return;
    }
    let t = tree();
    let out = stdout(&run(t.path(), &[]));
    assert!(
        out.contains("gc: freed ") && out.contains(" MiB in target/debug/build"),
        "{out}"
    );
    assert!(mib(&out, "freed") >= 1, "{out}");
    assert!(
        !exists(t.path(), &format!("foo/{STALE}")),
        "stale variant kept"
    );
    assert!(
        exists(t.path(), &format!("foo/{FRESH}")),
        "fresh variant removed"
    );
    assert!(!exists(t.path(), "qux"), "emptied crate dir kept");
    assert!(
        exists(t.path(), "foo/gggggggggggggggg"),
        "non-hex name removed"
    );
}

#[test]
fn leaves_the_old_layout_alone() {
    if !have_flock() {
        return;
    }
    let t = tree();
    run(t.path(), &[]);
    assert!(exists(t.path(), "bar-0123456789abcdef/output"));
    assert!(
        exists(t.path(), "baz-0123456789abcdef"),
        "empty old-layout dir removed"
    );
}

#[test]
fn dry_run_reports_the_same_amount_and_removes_nothing() {
    if !have_flock() {
        return;
    }
    let t = tree();
    let dry = stdout(&run(t.path(), &["--dry-run"]));
    assert!(dry.contains("gc: would free "), "{dry}");
    assert!(exists(t.path(), &format!("foo/{STALE}")));
    assert!(exists(t.path(), &format!("qux/{STALE}")));
    let real = stdout(&run(t.path(), &[]));
    assert_eq!(
        mib(&dry, "would free"),
        mib(&real, "freed"),
        "{dry} / {real}"
    );
}

#[test]
fn skips_a_profile_that_is_building() {
    if !have_flock() {
        return;
    }
    let t = tree();
    let lock = File::open(t.path().join("target/debug/.cargo-lock")).unwrap();
    lock.lock().unwrap();
    let out = stdout(&run(t.path(), &[]));
    assert!(
        out.contains("gc: target/debug is building; build dirs not pruned"),
        "{out}"
    );
    assert!(exists(t.path(), &format!("foo/{STALE}")));
    assert!(exists(t.path(), &format!("qux/{STALE}")));
}

#[test]
fn prunes_cross_targets_and_skips_dirs_without_a_cargo_lock() {
    if !have_flock() {
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let cross = t.path().join("target/x86_64-unknown-linux-musl/release");
    file(&cross.join(".cargo-build-lock"), 0, 0);
    file(&cross.join("build/foo").join(STALE).join("output"), 4, 30);
    let unlocked = t.path().join("target/release/build/foo").join(STALE);
    file(&unlocked.join("output"), 4, 30);
    let out = stdout(&run(t.path(), &[]));
    assert!(!cross.join("build/foo").exists(), "{out}");
    assert!(unlocked.exists(), "pruned a dir with no cargo lock");
}

#[test]
fn exits_quietly_without_a_target_dir() {
    let t = tempfile::tempdir().unwrap();
    let out = run(t.path(), &[]);
    assert!(out.stdout.is_empty() && out.stderr.is_empty());
}

#[test]
fn exits_zero_with_a_note_when_flock_is_missing() {
    let t = tree();
    let bin = t.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let bash =
        String::from_utf8(Command::new("which").arg("bash").output().unwrap().stdout).unwrap();
    std::os::unix::fs::symlink(bash.trim(), bin.join("bash")).unwrap();
    let out = Command::new(bin.join("bash"))
        .arg(script())
        .current_dir(t.path())
        .env("PATH", &bin)
        .env("GC_DAYS", "1")
        .env_remove("CARGO_TARGET_DIR")
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(stdout(&out), "gc: flock not found; build dirs not pruned\n");
    assert!(exists(t.path(), &format!("foo/{STALE}")));
}
