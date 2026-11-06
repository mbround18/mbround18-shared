//! contracts/install.md: byte-identical merges, idempotency, invalid input and path resolution.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
};

use mbr_mcp_install::{Changed, Entry, Error, Target, install_at, uninstall_at};

fn fixture(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    fs::read_to_string(path).unwrap()
}

fn entry() -> Entry {
    Entry {
        name: "x".to_owned(),
        command: "x-mcp".to_owned(),
        args: vec!["--log".to_owned(), "info".to_owned()],
        env: BTreeMap::from([("X_MAX_BYTES".to_owned(), "40000".to_owned())]),
    }
}

fn seeded(name: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    fs::write(&path, fixture(name)).unwrap();
    (dir, path)
}

fn round_trip(prefix: &str) {
    let (_dir, path) = seeded(&format!("{prefix}.before.json"));
    assert_eq!(install_at(&entry(), &path).unwrap(), Changed::Added);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        fixture(&format!("{prefix}.after.json"))
    );

    let mtime = fs::metadata(&path).unwrap().modified().unwrap();
    assert_eq!(install_at(&entry(), &path).unwrap(), Changed::Unchanged);
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), mtime);

    assert_eq!(uninstall_at("x", &path).unwrap(), Changed::Removed);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        fixture(&format!("{prefix}.before.json"))
    );
    assert_eq!(uninstall_at("x", &path).unwrap(), Changed::Unchanged);
}

#[test]
fn claude_round_trip_is_byte_identical() {
    round_trip("claude");
}

#[test]
fn gemini_round_trip_is_byte_identical() {
    round_trip("gemini");
}

#[test]
fn copilot_round_trip_is_byte_identical() {
    round_trip("copilot");
}

#[test]
fn tab_indentation_is_preserved() {
    round_trip("claude.tabs");
}

#[test]
fn a_different_entry_is_updated_in_place() {
    let (_dir, path) = seeded("claude.after.json");
    let mut changed = entry();
    changed.args.clear();
    assert_eq!(install_at(&changed, &path).unwrap(), Changed::Updated);
    let text = fs::read_to_string(&path).unwrap();
    let a = text.find("\"a\"").unwrap();
    let x = text.find("\"x\"").unwrap();
    let projects = text.find("\"projects\"").unwrap();
    assert!(a < x && x < projects, "order changed:\n{text}");
    assert!(text.contains("\"x\": {\n      \"command\": \"x-mcp\",\n      \"args\": [],\n"));
}

#[test]
fn missing_file_and_parents_are_created() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested/dir/settings.json");
    let bare = Entry {
        name: "x".to_owned(),
        command: "x-mcp".to_owned(),
        args: Vec::new(),
        env: BTreeMap::new(),
    };
    assert_eq!(install_at(&bare, &path).unwrap(), Changed::Added);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "{\n  \"mcpServers\": {\n    \"x\": {\n      \"command\": \"x-mcp\",\n      \"args\": [],\n      \"env\": {}\n    }\n  }\n}\n"
    );
}

#[test]
fn uninstall_of_a_missing_file_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("absent/settings.json");
    assert_eq!(uninstall_at("x", &path).unwrap(), Changed::Unchanged);
    assert!(!path.exists());
    assert!(!path.parent().unwrap().exists());
}

#[test]
fn invalid_json_is_a_config_error_and_bytes_are_untouched() {
    for bad in ["not json", "[1, 2]", "{\"mcpServers\": []}"] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.json");
        fs::write(&path, bad).unwrap();
        for result in [install_at(&entry(), &path), uninstall_at("x", &path)] {
            match result {
                Err(Error::Config { path: p, reason }) => {
                    assert_eq!(p, path);
                    assert_ne!(reason, String::new());
                }
                other => panic!("{bad}: expected Config, got {other:?}"),
            }
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), bad);
        assert_eq!(
            fs::read_dir(dir.path()).unwrap().count(),
            1,
            "temp file left behind"
        );
    }
}

#[test]
fn missing_trailing_newline_stays_missing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("c.json");
    fs::write(&path, "{\n  \"k\": 1\n}").unwrap();
    install_at(&entry(), &path).unwrap();
    let text = fs::read_to_string(&path).unwrap();
    assert!(
        text.starts_with("{\n  \"k\": 1,\n  \"mcpServers\": {"),
        "{text}"
    );
    assert!(text.ends_with("\n}"), "{text:?}");
}

#[cfg(unix)]
#[test]
fn file_mode_is_preserved() {
    use std::os::unix::fs::PermissionsExt;
    let (_dir, path) = seeded("claude.before.json");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    install_at(&entry(), &path).unwrap();
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    uninstall_at("x", &path).unwrap();
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o640
    );
}

#[cfg(unix)]
#[test]
fn a_symlinked_config_is_written_through() {
    let (dir, real) = seeded("claude.before.json");
    let link = dir.path().join("link.json");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    install_at(&entry(), &link).unwrap();
    assert!(
        fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        fs::read_to_string(&real).unwrap(),
        fixture("claude.after.json")
    );
}

fn lookup(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

#[test]
fn default_paths_hang_off_home() {
    let env = lookup(&[("HOME", "/h")]);
    assert_eq!(
        Target::Claude.resolve_path(&env).unwrap(),
        PathBuf::from("/h/.claude.json")
    );
    assert_eq!(
        Target::Gemini.resolve_path(&env).unwrap(),
        PathBuf::from("/h/.gemini/settings.json")
    );
    assert_eq!(
        Target::Copilot.resolve_path(&env).unwrap(),
        PathBuf::from("/h/.github/copilot/mcp.json")
    );
}

#[test]
fn config_path_env_overrides_home() {
    let env = lookup(&[
        ("CLAUDE_CONFIG_PATH", "/c.json"),
        ("GEMINI_CONFIG_PATH", "/g.json"),
        ("COPILOT_CONFIG_PATH", "/p.json"),
    ]);
    assert_eq!(
        Target::Claude.resolve_path(&env).unwrap(),
        PathBuf::from("/c.json")
    );
    assert_eq!(
        Target::Gemini.resolve_path(&env).unwrap(),
        PathBuf::from("/g.json")
    );
    assert_eq!(
        Target::Copilot.resolve_path(&env).unwrap(),
        PathBuf::from("/p.json")
    );
    assert_eq!(Target::Gemini.env_override(), "GEMINI_CONFIG_PATH");
}

#[test]
fn no_home_and_no_override_is_no_home() {
    let env = lookup(&[("HOME", ""), ("CLAUDE_CONFIG_PATH", "")]);
    assert!(matches!(
        Target::Claude.resolve_path(&env),
        Err(Error::NoHome)
    ));
    assert!(matches!(
        Target::Copilot.resolve_path(&lookup(&[])),
        Err(Error::NoHome)
    ));
}

#[test]
fn targets_parse_by_name() {
    assert_eq!("claude".parse::<Target>().unwrap(), Target::Claude);
    assert_eq!("gemini".parse::<Target>().unwrap(), Target::Gemini);
    assert_eq!("copilot".parse::<Target>().unwrap(), Target::Copilot);
    let err = "cursor".parse::<Target>().unwrap_err();
    assert_eq!(
        err.to_string(),
        "unknown target `cursor` (expected claude, gemini or copilot)"
    );
}
