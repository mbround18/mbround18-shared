//! Building a workspace example binary from a test.
//!
//! Cargo sets `CARGO_BIN_EXE_<name>` only for the crate's own binaries, not for examples or
//! other crates, so a test that needs one builds it with the same `cargo` and asks Cargo
//! where the executable went.

use std::{
    collections::HashMap,
    io::BufRead,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{Mutex, OnceLock},
};

use serde_json::Value;

use crate::{Error, Result};

static BUILT: OnceLock<Mutex<HashMap<(String, String), PathBuf>>> = OnceLock::new();

/// Runs `cargo build --example <example> -p <package>` once per process and returns the
/// executable's path, as reported by Cargo's JSON messages.
///
/// # Errors
///
/// [`Error::Spawn`] if `cargo` cannot run; [`Error::Protocol`] if the build fails or reports
/// no executable.
///
/// # Panics
///
/// If the cache mutex was poisoned by an earlier panicking build.
// The cache lock is held across the build so concurrent tests build each example once.
#[allow(clippy::significant_drop_tightening)]
pub fn build_example(package: &str, example: &str) -> Result<PathBuf> {
    let cache = BUILT.get_or_init(Mutex::default);
    #[allow(clippy::expect_used)]
    let mut cache = cache.lock().expect("example build cache poisoned");
    let key = (package.to_owned(), example.to_owned());
    if let Some(path) = cache.get(&key) {
        return Ok(path.clone());
    }
    let cargo = env!("CARGO");
    let output = Command::new(cargo)
        .args([
            "build",
            "--message-format=json",
            "--example",
            example,
            "-p",
            package,
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|source| Error::Spawn {
            bin: cargo.into(),
            source,
        })?;
    if !output.status.success() {
        return Err(Error::Protocol(format!(
            "`cargo build --example {example} -p {package}` failed ({})",
            output.status
        )));
    }
    let path = output
        .stdout
        .lines()
        .map_while(std::result::Result::ok)
        .filter_map(|line| serde_json::from_str::<Value>(&line).ok())
        .filter(|m| m.get("reason").and_then(Value::as_str) == Some("compiler-artifact"))
        .filter(|m| m.pointer("/target/name").and_then(Value::as_str) == Some(example))
        .find_map(|m| {
            m.get("executable")
                .and_then(Value::as_str)
                .map(PathBuf::from)
        })
        .ok_or_else(|| {
            Error::Protocol(format!(
                "cargo reported no executable for example {example}"
            ))
        })?;
    cache.insert(key, path.clone());
    Ok(path)
}
