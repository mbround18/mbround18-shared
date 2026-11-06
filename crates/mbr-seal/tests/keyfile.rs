//! T053: key files, modes, env/lookup resolution, `KeyRing::from_lookup`.
#![allow(clippy::unwrap_used, clippy::expect_used)]
#![cfg(unix)]

use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use mbr_seal::{KeyRing, MasterKey, RecordBinding, SealError, Sealer};
use mbr_testkit_http::capture_logs;
use tempfile::TempDir;

const HEX: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";

fn write(dir: &Path, name: &str, bytes: &[u8], mode: u32) -> PathBuf {
    let p = dir.join(name);
    fs::write(&p, bytes).unwrap();
    fs::set_permissions(&p, fs::Permissions::from_mode(mode)).unwrap();
    p
}

fn same_key(a: &MasterKey, b: &MasterKey) -> bool {
    let binding = RecordBinding {
        table: "t",
        id: "1",
        tenant: None,
        schema_version: 0,
    };
    let blob = Sealer::builder(KeyRing::new(1, a.clone()))
        .build()
        .seal(&binding, b"probe")
        .unwrap();
    Sealer::builder(KeyRing::new(1, b.clone()))
        .build()
        .open(&binding, &blob)
        .is_ok()
}

#[test]
fn strict_modes_load_permissive_modes_refuse() {
    let dir = TempDir::new().unwrap();
    let raw: Vec<u8> = (0u8..32).collect();
    for mode in [0o400, 0o600] {
        let p = write(dir.path(), &format!("k{mode:o}"), &raw, mode);
        assert!(MasterKey::from_file(&p, false).is_ok(), "{mode:o}");
    }
    for mode in [0o640, 0o644, 0o666, 0o604] {
        let p = write(dir.path(), &format!("k{mode:o}"), &raw, mode);
        match MasterKey::from_file(&p, false) {
            Err(SealError::InsecureKeyFile { path, mode: m }) => {
                assert_eq!(path, p);
                assert_eq!(m, mode);
            }
            other => panic!("{mode:o}: {other:?}"),
        }
    }
}

#[test]
fn allow_permissive_mode_warns_once_per_load() {
    let dir = TempDir::new().unwrap();
    let p = write(dir.path(), "k", HEX.as_bytes(), 0o644);
    let logs = capture_logs();
    let key = MasterKey::from_file(&p, true).unwrap();
    assert!(same_key(&key, &MasterKey::from_bytes(hex_key())));
    logs.assert_once(tracing::Level::WARN, "readable by group or others");
    let warn = logs
        .find(tracing::Level::WARN, "readable by group")
        .unwrap();
    assert_eq!(warn.fields["mode"], "0644");
}

#[test]
fn hex_raw_and_newline_variants() {
    let dir = TempDir::new().unwrap();
    let want = MasterKey::from_bytes(hex_key());
    for (name, content) in [
        ("hex", HEX.as_bytes().to_vec()),
        ("hex-nl", format!("{HEX}\n").into_bytes()),
        ("raw", hex_key().to_vec()),
    ] {
        let p = write(dir.path(), name, &content, 0o600);
        assert!(
            same_key(&MasterKey::from_file(&p, false).unwrap(), &want),
            "{name}"
        );
    }
}

#[test]
fn bad_material_never_echoes_bytes() {
    let dir = TempDir::new().unwrap();
    let secret = b"SECRET-SECRET-SECRET-SECRET-123"; // 31 bytes
    for (name, content) in [
        ("short", secret.to_vec()),
        ("hex65", format!("{HEX}0").into_bytes()),
        ("empty", Vec::new()),
        ("nothex", vec![b'z'; 64]),
    ] {
        let p = write(dir.path(), name, &content, 0o600);
        let err = MasterKey::from_file(&p, false).err().unwrap();
        assert!(
            matches!(err, SealError::InvalidKeyMaterial),
            "{name}: {err:?}"
        );
        let text = err.to_string();
        assert!(!text.contains("SECRET"), "{text}");
        assert!(!text.contains(HEX), "{text}");
    }
    match MasterKey::from_file(dir.path().join("missing"), false) {
        Err(SealError::Io { path, .. }) => assert!(path.ends_with("missing")),
        other => panic!("{other:?}"),
    }
}

#[test]
fn lookup_resolution_order() {
    let dir = TempDir::new().unwrap();
    let want = MasterKey::from_bytes(hex_key());
    let file = write(dir.path(), "k", HEX.as_bytes(), 0o600);
    let b64_raw = base64::engine::general_purpose::STANDARD.encode(hex_key());
    let b64_hex = base64::engine::general_purpose::STANDARD.encode(HEX);

    let plain = HashMap::from([("MASTER_KEY".to_owned(), HEX.to_owned())]);
    assert!(same_key(
        &MasterKey::from_lookup(&plain, "MASTER_KEY").unwrap(),
        &want
    ));

    let via_file = HashMap::from([(
        "MASTER_KEY_FILE".to_owned(),
        file.to_string_lossy().into_owned(),
    )]);
    assert!(same_key(
        &MasterKey::from_lookup(&via_file, "MASTER_KEY").unwrap(),
        &want
    ));

    for b64 in [b64_raw, b64_hex] {
        let via_b64 = HashMap::from([("MASTER_KEY_BASE64".to_owned(), b64)]);
        assert!(same_key(
            &MasterKey::from_lookup(&via_b64, "MASTER_KEY").unwrap(),
            &want
        ));
    }

    let none: HashMap<String, String> = HashMap::new();
    match MasterKey::from_lookup(&none, "MASTER_KEY") {
        Err(SealError::Config(msg)) => assert!(msg.contains("MASTER_KEY_FILE"), "{msg}"),
        other => panic!("{other:?}"),
    }

    // A permissive file through the lookup is refused unless allowed.
    let loose = write(dir.path(), "loose", HEX.as_bytes(), 0o644);
    let via_loose = HashMap::from([(
        "MASTER_KEY_FILE".to_owned(),
        loose.to_string_lossy().into_owned(),
    )]);
    assert!(matches!(
        MasterKey::from_lookup(&via_loose, "MASTER_KEY"),
        Err(SealError::InsecureKeyFile { .. })
    ));
    assert!(MasterKey::from_lookup_with(&via_loose, "MASTER_KEY", true).is_ok());

    let bad_b64 = HashMap::from([("MASTER_KEY_BASE64".to_owned(), "not base64!".to_owned())]);
    assert!(matches!(
        MasterKey::from_lookup(&bad_b64, "MASTER_KEY"),
        Err(SealError::InvalidKeyMaterial)
    ));
}

#[test]
fn ring_from_lookup_with_retired_versions() {
    let dir = TempDir::new().unwrap();
    let v1 = write(dir.path(), "v1", &[1u8; 32], 0o400);
    let lookup = HashMap::from([
        ("MASTER_KEY".to_owned(), HEX.to_owned()),
        ("MASTER_KEY_VERSION".to_owned(), "3".to_owned()),
        (
            "MASTER_KEY_V1_FILE".to_owned(),
            v1.to_string_lossy().into_owned(),
        ),
        ("MASTER_KEY_V2".to_owned(), "22".repeat(32)),
    ]);
    let ring = KeyRing::from_lookup(&lookup).unwrap();
    assert_eq!(ring.primary_version(), 3);
    assert_eq!(ring.versions().collect::<Vec<_>>(), vec![1, 2, 3]);

    // v1 blob opens, v3 primary seals.
    let binding = RecordBinding {
        table: "t",
        id: "1",
        tenant: None,
        schema_version: 0,
    };
    let old = Sealer::builder(KeyRing::new(1, MasterKey::from_bytes([1u8; 32])))
        .build()
        .seal(&binding, b"old")
        .unwrap();
    let sealer = Sealer::builder(ring).build();
    assert_eq!(sealer.open(&binding, &old).unwrap().as_slice(), b"old");
    assert_eq!(
        Sealer::key_version(&sealer.seal(&binding, b"new").unwrap()).unwrap(),
        3
    );

    // Defaults: version 1, no retired keys.
    let only = HashMap::from([("MASTER_KEY".to_owned(), HEX.to_owned())]);
    let ring = KeyRing::from_lookup(&only).unwrap();
    assert_eq!(ring.primary_version(), 1);
    assert_eq!(ring.versions().count(), 1);

    // Errors.
    let dup = HashMap::from([
        ("MASTER_KEY".to_owned(), HEX.to_owned()),
        ("MASTER_KEY_VERSION".to_owned(), "2".to_owned()),
        ("MASTER_KEY_V2".to_owned(), HEX.to_owned()),
    ]);
    assert!(matches!(
        KeyRing::from_lookup(&dup),
        Err(SealError::Config(_))
    ));
    for bad in ["0", "x", "70000"] {
        let l = HashMap::from([
            ("MASTER_KEY".to_owned(), HEX.to_owned()),
            ("MASTER_KEY_VERSION".to_owned(), bad.to_owned()),
        ]);
        assert!(
            matches!(KeyRing::from_lookup(&l), Err(SealError::Config(_))),
            "{bad}"
        );
    }
    let missing: HashMap<String, String> = HashMap::new();
    assert!(matches!(
        KeyRing::from_lookup(&missing),
        Err(SealError::Config(_))
    ));
}

fn hex_key() -> [u8; 32] {
    let mut k = [0u8; 32];
    hex::decode_to_slice(HEX, &mut k).unwrap();
    k
}
