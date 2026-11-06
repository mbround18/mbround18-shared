//! `mk/bindings.mk` in a throwaway checkout (T018): `make bindings-check` passes on a fresh
//! `make bindings`, overwrites an uncommitted edit to a generated file, fails once a stale
//! generated file is committed, and `make wasm-check WASM_CRATES=example-contracts` passes.
//!
//! Ignored by default: it needs cargo, pnpm (with the store already filled by
//! `make web-install`), git and the `wasm32-unknown-unknown` target. Run it with
//! `cargo test -p mbr-contract-kit --all-features -- --ignored bindings`.
//!
//! The working tree (tracked and untracked, not ignored) is copied into a temp dir with its
//! own `git init`, so the real repository's index, HEAD and config are never touched. Nested
//! cargo builds go to `target/tmp/bindings-mk-target`, which stays warm between runs.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const HASH_FILE: &str = "packages/contracts/src/contract-hash.ts";

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

/// A command in `dir` with git isolated from the user's and the system's config, and no
/// inherited Make or git state from an outer `make` or hook.
fn cmd(dir: &Path, program: &str, args: &[&str]) -> Command {
    let mut c = Command::new(program);
    c.args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "CARGO_TARGET_DIR",
            Path::new(env!("CARGO_TARGET_TMPDIR")).join("bindings-mk-target"),
        )
        .env_remove("CARGO_MAKEFLAGS")
        .env_remove("MAKEFLAGS")
        .env_remove("MFLAGS")
        .env_remove("MAKELEVEL")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE");
    c
}

fn run(dir: &Path, program: &str, args: &[&str]) -> Output {
    cmd(dir, program, args)
        .output()
        .unwrap_or_else(|e| panic!("cannot start `{program}`: {e}"))
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn ok(dir: &Path, program: &str, args: &[&str]) -> Output {
    let out = run(dir, program, args);
    assert!(
        out.status.success(),
        "`{program} {}` failed ({}):\n{}",
        args.join(" "),
        out.status,
        text(&out)
    );
    out
}

fn commit(dir: &Path, message: &str) {
    ok(dir, "git", &["add", "-A"]);
    ok(
        dir,
        "git",
        &[
            "-c",
            "user.name=bindings-mk test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-q",
            "-m",
            message,
        ],
    );
}

/// Copies every tracked or untracked-but-not-ignored file of the real checkout into `to`.
/// Reads the file list with `git ls-files`, which does not change the repository.
fn copy_checkout(from: &Path, to: &Path) {
    let list = ok(
        from,
        "git",
        &[
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ],
    );
    let mut copied = 0usize;
    for rel in list.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()) {
        let rel = Path::new(std::str::from_utf8(rel).expect("utf-8 path"));
        let src = from.join(rel);
        if !src.is_file() {
            continue; // deleted in the working tree, or a submodule entry
        }
        let dst = to.join(rel);
        fs::create_dir_all(dst.parent().expect("parent")).expect("mkdir");
        fs::copy(&src, &dst).unwrap_or_else(|e| panic!("copy {}: {e}", rel.display()));
        copied += 1;
    }
    assert!(
        to.join("crates/mbr-contract-kit/mk/bindings.mk").is_file() && copied > 100,
        "checkout copy looks incomplete ({copied} files)"
    );
}

#[test]
#[ignore = "needs cargo, pnpm (filled store), git and the wasm32 target; run with --ignored bindings"]
fn bindings_mk_in_temp_checkout() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let dir = tmp.path();
    copy_checkout(&repo_root(), dir);

    ok(
        dir,
        "pnpm",
        &[
            "install",
            "--offline",
            "--frozen-lockfile",
            "--reporter",
            "silent",
        ],
    );
    ok(dir, "git", &["init", "-q", "-b", "main"]);

    // Baseline: whatever the copied tree held, commit a fresh `make bindings`, so the test
    // does not depend on the real checkout's generated files being up to date.
    ok(dir, "make", &["bindings"]);
    commit(dir, "baseline");

    // A second run over the committed output is clean (the generators are deterministic).
    ok(dir, "make", &["bindings-check"]);
    let status = ok(dir, "git", &["status", "--porcelain"]);
    assert!(
        status.stdout.is_empty(),
        "tree dirty after bindings-check:\n{}",
        text(&status)
    );

    // An uncommitted edit to a generated file is regenerated away; the check passes.
    let hash_path = dir.join(HASH_FILE);
    let committed = fs::read_to_string(&hash_path).expect("contract-hash.ts");
    fs::write(&hash_path, format!("{committed}//\n")).expect("tamper");
    ok(dir, "make", &["bindings-check"]);
    assert_eq!(
        fs::read_to_string(&hash_path).expect("contract-hash.ts"),
        committed,
        "bindings did not rewrite contract-hash.ts"
    );

    // A stale generated file in the commit fails the check and names the file. The recipe
    // exits 1, so `make` itself exits 2.
    fs::write(&hash_path, format!("{committed}//\n")).expect("tamper");
    commit(dir, "stale contract hash");
    let stale = run(dir, "make", &["bindings-check"]);
    let out = text(&stale);
    assert_eq!(
        stale.status.code(),
        Some(2),
        "bindings-check should fail:\n{out}"
    );
    assert!(
        out.contains("generated files differ from the commit") && out.contains(HASH_FILE),
        "unexpected bindings-check output:\n{out}"
    );

    // The schema crate builds for wasm32 with its `wasm` feature (root Makefile sets
    // WASM_FEATURES_example-contracts).
    ok(
        dir,
        "make",
        &["wasm-check", "WASM_CRATES=example-contracts"],
    );
    let wasm = ok(
        dir,
        "make",
        &["-n", "wasm-check", "WASM_CRATES=example-contracts"],
    );
    let plan = text(&wasm);
    assert!(
        plan.contains("--target wasm32-unknown-unknown -p example-contracts --no-default-features")
            && !plan.contains("-p mbr-contract-kit"),
        "WASM_CRATES override not honoured:\n{plan}"
    );
}
