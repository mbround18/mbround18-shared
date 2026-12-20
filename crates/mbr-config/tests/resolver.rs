//! Contract tests for `contracts/env-resolution.md`. Every case uses a `HashMap` lookup and
//! `MemFs`; nothing here reads the process environment.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::io::ErrorKind;
use std::sync::{Arc, Mutex};

use mbr_config::{ConfigError, MemFs, Resolver, Source};
use secrecy::ExposeSecret as _;
use tracing_subscriber::fmt::MakeWriter;

const B64_HUNTER2_NL: &str = "aHVudGVyMgo="; // "hunter2\n"
const B64_HUNTER2: &str = "aHVudGVyMg=="; // "hunter2"

fn map(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

fn fs() -> MemFs {
    MemFs::new()
        .with("/run/secrets/db", "hunter2\n")
        .with("/run/secrets/empty", "\n")
        .with_dir("/run/secrets")
}

fn resolver(pairs: &[(&str, &str)]) -> Resolver<HashMap<String, String>, MemFs> {
    Resolver::from_lookup(map(pairs)).with_fs(fs())
}

// ---- precedence -------------------------------------------------------------------------

#[test]
fn plain_env_wins_over_file_and_base64() {
    let r = resolver(&[
        ("DB_PASSWORD", "plain"),
        ("DB_PASSWORD_FILE", "/run/secrets/db"),
        ("DB_PASSWORD_BASE64", B64_HUNTER2),
    ]);
    let (value, source) = r.resolve("DB_PASSWORD").unwrap().unwrap();
    assert_eq!(value.expose_secret(), "plain");
    assert_eq!(source, Source::Env);
}

#[test]
fn file_wins_over_base64() {
    let r = resolver(&[
        ("DB_PASSWORD_FILE", "/run/secrets/db"),
        ("DB_PASSWORD_BASE64", "eHg="),
    ]);
    let (value, source) = r.resolve("DB_PASSWORD").unwrap().unwrap();
    assert_eq!(value.expose_secret(), "hunter2");
    assert_eq!(source, Source::File);
}

#[test]
fn each_variant_alone_resolves() {
    assert_eq!(
        resolver(&[("X", "hunter2")])
            .secret("X")
            .unwrap()
            .expose_secret(),
        "hunter2"
    );
    assert_eq!(
        resolver(&[("X_FILE", "/run/secrets/db")])
            .secret("X")
            .unwrap()
            .expose_secret(),
        "hunter2"
    );
    let r = resolver(&[("X_BASE64", B64_HUNTER2)]);
    let (value, source) = r.resolve("X").unwrap().unwrap();
    assert_eq!(value.expose_secret(), "hunter2");
    assert_eq!(source, Source::Base64);
}

#[test]
fn empty_plain_value_falls_through_to_file() {
    let r = resolver(&[("X", ""), ("X_FILE", "/run/secrets/db")]);
    let (value, source) = r.resolve("X").unwrap().unwrap();
    assert_eq!(value.expose_secret(), "hunter2");
    assert_eq!(source, Source::File);
}

#[test]
fn source_display_is_lowercase() {
    assert_eq!(Source::Env.to_string(), "env");
    assert_eq!(Source::File.to_string(), "file");
    assert_eq!(Source::Base64.to_string(), "base64");
}

// ---- trimming ---------------------------------------------------------------------------

fn file_value(contents: &str) -> String {
    let r =
        Resolver::from_lookup(map(&[("X_FILE", "/f")])).with_fs(MemFs::new().with("/f", contents));
    r.string("X").unwrap()
}

#[test]
fn file_trims_exactly_one_newline() {
    assert_eq!(file_value("hunter2\n"), "hunter2");
    assert_eq!(file_value("hunter2\r\n"), "hunter2");
    assert_eq!(file_value("hunter2\n\n"), "hunter2\n");
    assert_eq!(file_value(" a b \n"), " a b ");
    assert_eq!(file_value("hunter2"), "hunter2");
}

#[test]
fn base64_is_trimmed_like_a_file() {
    assert_eq!(
        resolver(&[("X_BASE64", B64_HUNTER2_NL)])
            .string("X")
            .unwrap(),
        "hunter2"
    );
}

#[test]
fn plain_env_is_never_trimmed() {
    assert_eq!(resolver(&[("X", "x ")]).string("X").unwrap(), "x ");
    assert_eq!(resolver(&[("X", "x\n")]).string("X").unwrap(), "x\n");
}

// ---- errors -----------------------------------------------------------------------------

#[test]
fn none_set_is_missing_or_none() {
    let r = resolver(&[]);
    match r.secret("DB_PASSWORD").unwrap_err() {
        ConfigError::Missing { name } => assert_eq!(name, "DB_PASSWORD"),
        other => panic!("{other:?}"),
    }
    assert!(r.secret_opt("DB_PASSWORD").unwrap().is_none());
    assert!(r.string_opt("DB_PASSWORD").unwrap().is_none());
    assert!(r.parse_opt::<u16>("PORT").unwrap().is_none());
}

#[test]
fn missing_file_is_read_error_with_path() {
    let err = resolver(&[("X_FILE", "/run/secrets/nope")])
        .secret("X")
        .unwrap_err();
    match &err {
        ConfigError::Read { name, path, source } => {
            assert_eq!(name, "X");
            assert_eq!(path.to_str().unwrap(), "/run/secrets/nope");
            assert_eq!(source.kind(), ErrorKind::NotFound);
        }
        other => panic!("{other:?}"),
    }
    assert!(err.to_string().contains("/run/secrets/nope"));
    assert!(err.to_string().contains("X_FILE"));
}

#[test]
fn directory_is_read_error() {
    let err = resolver(&[("X_FILE", "/run/secrets")])
        .secret("X")
        .unwrap_err();
    match err {
        ConfigError::Read { source, .. } => assert_eq!(source.kind(), ErrorKind::IsADirectory),
        other => panic!("{other:?}"),
    }
}

#[test]
fn empty_file_is_read_error_unless_allowed() {
    let err = resolver(&[("X_FILE", "/run/secrets/empty")])
        .secret("X")
        .unwrap_err();
    match err {
        ConfigError::Read { source, .. } => {
            assert_eq!(source.kind(), ErrorKind::InvalidData);
            assert!(source.to_string().contains("empty"));
        }
        other => panic!("{other:?}"),
    }
    let r = resolver(&[("X_FILE", "/run/secrets/empty")]).allow_empty();
    assert_eq!(r.string("X").unwrap(), "");
}

#[test]
fn invalid_base64_is_decode_without_payload() {
    let err = resolver(&[("X_BASE64", "not*base64!")])
        .secret("X")
        .unwrap_err();
    assert!(matches!(err, ConfigError::Decode { ref name } if name == "X"));
    assert!(!err.to_string().contains("not*base64"));
    // valid base64 of non-UTF-8 bytes
    let err = resolver(&[("X_BASE64", "/w==")]).secret("X").unwrap_err();
    assert!(matches!(err, ConfigError::Decode { .. }));
}

#[test]
fn parse_failure_is_invalid_without_input() {
    let err = resolver(&[("PORT", "abc")])
        .parse::<u16>("PORT")
        .unwrap_err();
    match &err {
        ConfigError::Invalid { field, reason } => {
            assert_eq!(field, "PORT");
            assert!(!reason.contains("abc"), "{reason}");
            assert!(reason.contains("u16"), "{reason}");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        resolver(&[("PORT", "8081")]).parse::<u16>("PORT").unwrap(),
        8081
    );
}

// ---- redaction / tracing ----------------------------------------------------------------

#[test]
fn secret_debug_is_redacted() {
    let secret = resolver(&[("X", "hunter2")]).secret("X").unwrap();
    let debug = format!("{secret:?}");
    assert!(debug.contains("[REDACTED]"), "{debug}");
    assert!(!debug.contains("hunter2"), "{debug}");
}

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Capture {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Capture {
    type Writer = Self;
    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

#[test]
fn tracing_events_name_sources_but_never_values() {
    let capture = Capture::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(capture.clone())
        .with_max_level(tracing::Level::DEBUG)
        .with_ansi(false)
        .finish();
    let r = resolver(&[
        ("DB_PASSWORD_FILE", "/run/secrets/db"),
        ("DB_PASSWORD_BASE64", B64_HUNTER2),
    ]);
    keep_callsites_interested();
    tracing::subscriber::with_default(subscriber, || {
        assert_eq!(r.secret("DB_PASSWORD").unwrap().expose_secret(), "hunter2");
    });
    let text = String::from_utf8(capture.0.lock().unwrap().clone()).unwrap();
    let warns: Vec<&str> = text.lines().filter(|l| l.contains("WARN")).collect();
    assert_eq!(warns.len(), 1, "{text}");
    assert!(warns[0].contains("DB_PASSWORD_BASE64"), "{text}");
    let debugs: Vec<&str> = text.lines().filter(|l| l.contains("DEBUG")).collect();
    assert_eq!(debugs.len(), 1, "{text}");
    assert!(debugs[0].contains("source=file"), "{text}");
    assert!(!text.contains("hunter2"), "{text}");
    assert!(!text.contains(B64_HUNTER2), "{text}");
}

/// Keeps one always-interested subscriber registered for the whole process.
///
/// `tracing` caches, per callsite, whether any registered subscriber is interested. A callsite
/// first reached on a thread with no subscriber can cache "never" at the moment another thread
/// installs its own, and that thread's capture then misses the event. With this one held, the
/// cache can only say "always", so each thread's own default decides. It is nobody's default,
/// so it records nothing and leaves the global default free.
fn keep_callsites_interested() {
    static KEEP: std::sync::OnceLock<tracing::Dispatch> = std::sync::OnceLock::new();
    KEEP.get_or_init(|| tracing::Dispatch::new(tracing_subscriber::registry()));
}
