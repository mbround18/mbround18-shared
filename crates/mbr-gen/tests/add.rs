//! `add`: capability edits that keep local changes (T049).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::literal_string_with_formatting_args,
    reason = "compose text holds ${VAR} interpolation, not format args"
)]

mod common;

use std::fs;

use mbr_gen::{Action, Capability, Error, Kind, Manifest, TemplateSet, add, apply};

#[test]
fn add_nats_merges_cargo_and_compose() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let spec = common::spec(Kind::Service, &[Capability::Postgres]);
    let manifest = common::generate(dir, &spec);

    // Local edits: a comment and a dependency in the root Cargo.toml, an extra compose service.
    let root = fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    let root = root.replacen(
        "[workspace.dependencies]\n",
        "[workspace.dependencies]\n# pinned by hand\nitoa = \"1\"\n",
        1,
    );
    fs::write(dir.join("Cargo.toml"), &root).unwrap();
    let compose = fs::read_to_string(dir.join("compose.yaml")).unwrap();
    let compose = compose.replacen(
        "services:\n",
        "services:\n  mailpit:\n    image: axllent/mailpit\n    restart: ${RESTART_POLICY:-no}\n",
        1,
    );
    fs::write(dir.join("compose.yaml"), &compose).unwrap();

    let set = TemplateSet::embedded().unwrap();
    let addition = add(dir, &manifest, Capability::Nats, &set).unwrap();
    let plan = &addition.plan;
    let action = |p: &str| {
        plan.files
            .iter()
            .find(|f| f.path == p)
            .unwrap_or_else(|| panic!("{p}: {plan}"))
            .action
    };
    assert_eq!(action("Cargo.toml"), Action::Edit);
    assert_eq!(action("compose.yaml"), Action::Edit);
    assert_eq!(action("apps/roanoke/Cargo.toml"), Action::Edit);

    let mut m = addition.manifest.clone();
    apply(dir, plan, &addition.rendered, &[], &mut m).unwrap();
    m.save(dir).unwrap();

    let root = fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    assert!(root.contains("# pinned by hand\nitoa = \"1\"\n"), "{root}");
    assert!(root.contains("mbr-events-nats"), "{root}");
    let pos = |s: &str| root.find(s).unwrap_or_else(|| panic!("{s}"));
    assert!(
        pos("[workspace]") < pos("[workspace.dependencies]"),
        "table order kept"
    );
    let app = fs::read_to_string(dir.join("apps/roanoke/Cargo.toml")).unwrap();
    assert!(app.contains("mbr-events-nats"), "{app}");
    assert!(app.contains("mbr-store-postgres"), "{app}");
    let compose = fs::read_to_string(dir.join("compose.yaml")).unwrap();
    for s in [
        "  mailpit:",
        "  postgres:",
        "  nats:",
        "    command: [\"-js\"",
        "\nvolumes:\n",
        "  nats:\n",
    ] {
        assert!(compose.contains(s), "{s}: {compose}");
    }
    assert!(compose.find("  nats:").unwrap() < compose.find("\nvolumes:").unwrap());
    assert_eq!(
        compose.matches("restart:").count(),
        compose.matches("restart: ${RESTART_POLICY:-no}").count()
    );

    let reloaded = Manifest::load(dir).unwrap();
    assert!(reloaded.project.with.contains(&Capability::Nats));

    // Already on: nothing to do.
    let again = add(dir, &reloaded, Capability::Nats, &set).unwrap();
    assert_eq!(again.plan.files, []);
}

#[test]
fn add_on_untouched_project_matches_fresh_render() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let manifest = common::generate(dir, &common::spec(Kind::Service, &[]));
    let set = TemplateSet::embedded().unwrap();
    let addition = add(dir, &manifest, Capability::Outbox, &set).unwrap();
    assert!(addition.spec.has(Capability::Postgres) && addition.spec.has(Capability::Nats));
    let mut m = addition.manifest.clone();
    apply(dir, &addition.plan, &addition.rendered, &[], &mut m).unwrap();
    m.save(dir).unwrap();
    // The project is now exactly a fresh `new --with outbox`.
    let fresh = mbr_gen::render(&set, &addition.spec).unwrap();
    let plan = mbr_gen::plan_sync(dir, &m, &fresh).unwrap();
    assert_eq!(plan.changes(), 0, "{plan}");
    assert!(plan.with_action(Action::User).next().is_none(), "{plan}");
}

#[test]
fn add_postgres_to_lib_is_incompatible() {
    let tmp = tempfile::tempdir().unwrap();
    let manifest = common::generate(tmp.path(), &common::spec(Kind::Lib, &[]));
    let err = add(
        tmp.path(),
        &manifest,
        Capability::Postgres,
        &TemplateSet::embedded().unwrap(),
    )
    .unwrap_err();
    assert!(
        matches!(
            err,
            Error::Incompatible {
                capability: Capability::Postgres,
                kind: Kind::Lib,
                ..
            }
        ),
        "{err:?}"
    );
}
