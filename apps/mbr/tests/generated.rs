//! Generate every kind (and the service capability matrix) and build it with the real toolchain:
//! `cargo generate-lockfile`, `clippy -D warnings` and `test`, all `--offline`, sharing
//! `target/mbr-gen-it`. Slow, so each test is `#[ignore]`:
//! `cargo test -p mbr --features integration -- --ignored`.
#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::process::Command;

const REPO: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

fn run(dir: &Path, program: &str, args: &[&str]) -> bool {
    let status = Command::new(program)
        .args(args)
        .current_dir(dir)
        .env(
            "CARGO_TARGET_DIR",
            Path::new(REPO).join("target/mbr-gen-it"),
        )
        .status()
        .unwrap_or_else(|e| panic!("{program}: {e}"));
    status.success()
}

fn generate(label: &str, args: &[&str]) -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(label);
    let source = format!("path={}", Path::new(REPO).canonicalize().unwrap().display());
    let mut new_args = vec![
        "new",
        "roanoke",
        "--dir",
        dir.to_str().unwrap(),
        "--offline",
        "--mbr-source",
        &source,
    ];
    new_args.extend_from_slice(args);
    let out = Command::new(env!("CARGO_BIN_EXE_mbr"))
        .args(&new_args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "mbr new {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    (tmp, dir)
}

fn build(label: &str, args: &[&str]) {
    let (_tmp, dir) = generate(label, args);
    assert!(
        run(&dir, "cargo", &["generate-lockfile", "--offline", "-q"]),
        "{label}: lockfile"
    );
    assert!(
        run(
            &dir,
            "cargo",
            &[
                "clippy",
                "--offline",
                "--all-targets",
                "-q",
                "--",
                "-D",
                "warnings"
            ]
        ),
        "{label}: clippy"
    );
    assert!(
        run(&dir, "cargo", &["test", "--offline", "-q"]),
        "{label}: test"
    );
    if dir.join("package.json").exists() {
        if run(&dir, "pnpm", &["install", "--offline", "--ignore-scripts"]) {
            assert!(run(&dir, "pnpm", &["-r", "build"]), "{label}: pnpm build");
        } else {
            eprintln!(
                "{label}: skipping the web build, `pnpm install --offline` failed (cold store?)"
            );
        }
    }
}

macro_rules! kinds {
    ($($test:ident => [$($arg:literal),*];)*) => {$(
        #[test]
        #[ignore = "slow: builds a generated project"]
        fn $test() {
            build(stringify!($test), &[$($arg),*]);
        }
    )*};
}

kinds! {
    lib => ["--kind", "lib"];
    cli => ["--kind", "cli", "--with", "otel"];
    mcp => ["--kind", "mcp", "--with", "nats,k8s,otel"];
    operator => ["--kind", "operator", "--with", "nats,k8s,otel"];
    service => ["--kind", "service"];
    web => ["--kind", "web"];
    service_full => ["--kind", "service", "--with",
        "postgres,mongo,redis,nats,outbox,auth,web,k8s,otel,mcp,graphql,flags"];
    service_postgres => ["--kind", "service", "--with", "postgres"];
    service_mongo => ["--kind", "service", "--with", "mongo"];
    service_redis => ["--kind", "service", "--with", "redis"];
    service_nats => ["--kind", "service", "--with", "nats"];
    service_outbox => ["--kind", "service", "--with", "outbox"];
    service_auth => ["--kind", "service", "--with", "auth"];
    service_mcp => ["--kind", "service", "--with", "mcp"];
    service_graphql => ["--kind", "service", "--with", "graphql"];
    service_flags => ["--kind", "service", "--with", "flags"];
}
