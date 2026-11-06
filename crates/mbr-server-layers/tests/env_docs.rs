//! Drift check: every environment variable this crate reads is documented in
//! `docs/guides/server.md` (T053).
#![allow(clippy::unwrap_used)]

use std::path::Path;

fn env_names(source: &str) -> Vec<String> {
    // `pub const NAME: &str = "VALUE";`
    source
        .lines()
        .filter_map(|line| {
            let rest = line.trim().strip_prefix("pub const ")?;
            let (name, rest) = rest.split_once(": &str = \"")?;
            let value = rest.split('"').next()?;
            (name == value).then(|| value.to_owned())
        })
        .collect()
}

#[test]
fn every_env_var_is_in_the_server_guide() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let guide = std::fs::read_to_string(root.join("../../docs/guides/server.md")).unwrap();
    let mut names = Vec::new();
    for file in ["src/hardening.rs", "src/cors.rs"] {
        names.extend(env_names(
            &std::fs::read_to_string(root.join(file)).unwrap(),
        ));
    }
    assert!(names.len() >= 10, "found only {names:?}");
    let missing: Vec<&String> = names
        .iter()
        .filter(|n| !guide.contains(&format!("`{n}`")))
        .collect();
    assert!(
        missing.is_empty(),
        "undocumented in docs/guides/server.md: {missing:?}"
    );
}
