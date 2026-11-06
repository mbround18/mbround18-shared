//! T074: `TokenCell`, `ServiceAccountToken` and `get_secret_key`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use mbr_auth_testkit::FakeClock;
use mbr_k8s_auth::{
    K8sAuthError, KEY_LEN, ServiceAccountToken, TokenCell, get_secret_key, secret_key_from_file,
};
use secrecy::ExposeSecret as _;

fn write(dir: &Path, name: &str, bytes: &[u8], mode: u32) -> std::path::PathBuf {
    let p = dir.join(name);
    fs::write(&p, bytes).unwrap();
    fs::set_permissions(&p, fs::Permissions::from_mode(mode)).unwrap();
    p
}

#[test]
fn the_cell_rereads_after_the_interval_and_keeps_the_last_token_on_failure() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "token", b"first\n", 0o600);
    let clock = Arc::new(FakeClock::new(SystemTime::now()));
    let cell = TokenCell::new(&path, Duration::from_secs(60), clock.clone()).unwrap();
    assert_eq!(
        cell.get().expose_secret(),
        "first",
        "trailing newline trimmed"
    );

    fs::write(&path, "second").unwrap();
    clock.advance(Duration::from_secs(59));
    assert_eq!(cell.get().expose_secret(), "first", "within the interval");
    clock.advance(Duration::from_secs(1));
    assert_eq!(
        cell.get().expose_secret(),
        "second",
        "re-read at the interval"
    );

    fs::remove_file(&path).unwrap();
    clock.advance(Duration::from_secs(60));
    assert_eq!(
        cell.get().expose_secret(),
        "second",
        "missing file keeps the last token"
    );
    assert!(cell.refresh().unwrap_err().is_missing());

    let dbg = format!("{cell:?}");
    assert!(
        dbg.contains("<redacted>") && !dbg.contains("second"),
        "{dbg}"
    );
    assert_eq!(cell.path(), path);
    assert_eq!(TokenCell::DEFAULT_INTERVAL, Duration::from_secs(60));
}

#[test]
fn a_missing_or_empty_token_file_fails_construction() {
    let dir = tempfile::tempdir().unwrap();
    let clock: Arc<FakeClock> = Arc::new(FakeClock::epoch());
    let err = TokenCell::from_path(dir.path().join("nope"), clock.clone()).unwrap_err();
    assert!(err.is_missing(), "{err:?}");
    assert_eq!(err.code(), "invalid_config");
    let empty = write(dir.path(), "empty", b"\n", 0o600);
    let err = TokenCell::from_path(empty, clock).unwrap_err();
    assert!(
        matches!(err, K8sAuthError::Io { .. }) && !err.is_missing(),
        "{err:?}"
    );
}

#[test]
fn the_service_account_token_has_the_kubelet_path_and_a_sensitive_bearer() {
    assert_eq!(
        ServiceAccountToken::default_path(),
        Path::new("/var/run/secrets/kubernetes.io/serviceaccount/token")
    );
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "token", b"eyJ.sa.token", 0o600);
    let clock = Arc::new(FakeClock::epoch());
    let sa = ServiceAccountToken::at(path, Duration::from_secs(5), clock).unwrap();
    let bearer = sa.bearer().unwrap();
    assert!(bearer.is_sensitive());
    assert_eq!(bearer.to_str().unwrap(), "Bearer eyJ.sa.token");
    assert_eq!(sa.get().expose_secret(), "eyJ.sa.token");
    assert_eq!(sa.cell().interval(), Duration::from_secs(5));
    // Not running in a pod here.
    assert!(ServiceAccountToken::projected(Arc::new(FakeClock::epoch())).is_err());
}

#[test]
fn secret_keys_from_files_check_mode_and_length() {
    let dir = tempfile::tempdir().unwrap();
    let raw = write(dir.path(), "raw", &[7u8; KEY_LEN], 0o400);
    assert_eq!(
        *secret_key_from_file(&raw).unwrap().expose_secret(),
        [7u8; KEY_LEN]
    );

    let hex = write(
        dir.path(),
        "hex",
        format!("{}\n", "ab".repeat(KEY_LEN)).as_bytes(),
        0o600,
    );
    assert_eq!(
        *secret_key_from_file(&hex).unwrap().expose_secret(),
        [0xab; KEY_LEN]
    );

    let open = write(dir.path(), "open", &[7u8; KEY_LEN], 0o644);
    let err = secret_key_from_file(&open).unwrap_err();
    assert!(
        matches!(err, K8sAuthError::InsecurePermissions { mode: 0o644, .. }),
        "{err:?}"
    );
    assert!(err.to_string().contains("0644"), "{err}");

    let group = write(dir.path(), "group", &[7u8; KEY_LEN], 0o640);
    assert!(matches!(
        secret_key_from_file(&group).unwrap_err(),
        K8sAuthError::InsecurePermissions { .. }
    ));

    let short = write(dir.path(), "short", &[7u8; KEY_LEN - 1], 0o400);
    let err = secret_key_from_file(&short).unwrap_err();
    assert!(
        matches!(
            err,
            K8sAuthError::WrongLength {
                expected: 32,
                actual: 31
            }
        ),
        "{err:?}"
    );

    assert!(
        secret_key_from_file(dir.path()).is_err(),
        "a directory is not a key"
    );
    assert!(
        secret_key_from_file(&dir.path().join("missing"))
            .unwrap_err()
            .is_missing()
    );
}

#[test]
fn secret_keys_from_the_environment_prefer_the_file_variable() {
    let dir = tempfile::tempdir().unwrap();
    let raw = write(dir.path(), "k", &[9u8; KEY_LEN], 0o400);
    let env = HashMap::from([
        ("MASTER_KEY_FILE".to_owned(), raw.display().to_string()),
        ("MASTER_KEY".to_owned(), "ff".repeat(KEY_LEN)),
    ]);
    assert_eq!(
        *get_secret_key(&env, "MASTER_KEY").unwrap().expose_secret(),
        [9u8; KEY_LEN]
    );

    let env = HashMap::from([(
        "MASTER_KEY".to_owned(),
        format!(" {} ", "0f".repeat(KEY_LEN)),
    )]);
    assert_eq!(
        *get_secret_key(&env, "MASTER_KEY").unwrap().expose_secret(),
        [0x0f; KEY_LEN]
    );

    let env = HashMap::from([("MASTER_KEY".to_owned(), "zz".repeat(KEY_LEN))]);
    let err = get_secret_key(&env, "MASTER_KEY").unwrap_err();
    assert!(matches!(err, K8sAuthError::Config(_)), "{err:?}");
    assert!(
        err.to_string().contains("MASTER_KEY") && !err.to_string().contains("zz"),
        "{err}"
    );

    let env = HashMap::from([("MASTER_KEY".to_owned(), "ab".repeat(KEY_LEN - 1))]);
    assert!(matches!(
        get_secret_key(&env, "MASTER_KEY").unwrap_err(),
        K8sAuthError::Config(_)
    ));

    let err = get_secret_key(&HashMap::<String, String>::new(), "MASTER_KEY").unwrap_err();
    assert!(err.to_string().contains("MASTER_KEY_FILE"), "{err}");
}
