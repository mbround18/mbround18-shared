//! Verbatim templates stay byte-identical to the repo's `templates/` (research R10). `ci.yml`
//! is a `.j2` here (it needs the toolchain and capability jobs), so only the k8s base and the gc script are shared.

use std::path::Path;

const PAIRS: &[(&str, &str)] = &[
    ("cap/k8s/deployment.yaml", "k8s/deployment.yaml"),
    ("cap/k8s/service.yaml", "k8s/service.yaml"),
    ("cap/k8s/httproute.yaml", "k8s/httproute.yaml"),
    ("cap/k8s/README.md", "k8s/README.md"),
];

#[test]
fn k8s_templates_match_the_repo_copies() {
    let ours = Path::new(env!("CARGO_MANIFEST_DIR")).join("templates");
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../templates");
    for (a, b) in PAIRS {
        let left = std::fs::read(ours.join(a)).unwrap_or_else(|e| panic!("{a}: {e}"));
        let right = std::fs::read(repo.join(b)).unwrap_or_else(|e| panic!("{b}: {e}"));
        assert!(left == right, "{a} differs from templates/{b}");
    }
}

#[test]
fn gc_script_matches_the_repo_copy() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let ours = std::fs::read(root.join("templates/common/scripts/gc-incremental.sh")).unwrap();
    let repo = std::fs::read(root.join("../../scripts/gc-incremental.sh")).unwrap();
    assert!(
        ours == repo,
        "templates/common/scripts/gc-incremental.sh differs from scripts/gc-incremental.sh"
    );
}
