//! `plan_sync` and `adopt` (data-model "State transitions", SC-004).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use mbr_gen::{Action, Kind, Manifest, Rendered, TemplateSet, adopt, apply, plan_sync, render};

fn rendered(spec: &mbr_gen::ProjectSpec) -> Vec<Rendered> {
    render(&TemplateSet::embedded().unwrap(), spec).unwrap()
}

/// The render with `path`'s bytes replaced, as a newer template set would produce.
fn bumped(mut files: Vec<Rendered>, path: &str, extra: &str) -> Vec<Rendered> {
    let r = files.iter_mut().find(|r| r.dest == path).unwrap();
    r.bytes.extend_from_slice(extra.as_bytes());
    files
}

fn action(plan: &mbr_gen::FilePlan, path: &str) -> Action {
    plan.files
        .iter()
        .find(|f| f.path == path)
        .unwrap_or_else(|| panic!("{path} not planned"))
        .action
}

#[test]
fn untouched_project_has_zero_changes() {
    let tmp = tempfile::tempdir().unwrap();
    let spec = common::spec(Kind::Service, &[]);
    let manifest = common::generate(tmp.path(), &spec);
    let plan = plan_sync(tmp.path(), &manifest, &rendered(&spec)).unwrap();
    assert_eq!(plan.changes(), 0, "{plan}");
    assert!(
        plan.files.iter().all(|f| f.action == Action::Unchanged),
        "{plan}"
    );
}

#[test]
fn classification_table() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let spec = common::spec(Kind::Service, &[]);
    let manifest = common::generate(dir, &spec);

    // Edited locally, template unchanged: record mismatch, but no conflict unless the render moves.
    fs::write(dir.join("clippy.toml"), "# mine\n").unwrap();
    // Edited locally to exactly what the new render will be: unchanged (record refreshed).
    let mut next = bumped(rendered(&spec), "rustfmt.toml", "# v2\n");
    let rustfmt = next
        .iter()
        .find(|r| r.dest == "rustfmt.toml")
        .unwrap()
        .bytes
        .clone();
    fs::write(dir.join("rustfmt.toml"), &rustfmt).unwrap();
    // Untouched, template changed: update.
    next = bumped(next, "Makefile", "# v2\n");
    // Edited locally and template changed: conflict.
    fs::write(dir.join("deny.toml"), "# mine\n").unwrap();
    next = bumped(next, "deny.toml", "# v2\n");
    // Deleted: new.
    fs::remove_file(dir.join(".dockerignore")).unwrap();
    // User-owned and edited: user.
    fs::write(dir.join("README.md"), "# mine\n").unwrap();

    let plan = plan_sync(dir, &manifest, &next).unwrap();
    assert_eq!(action(&plan, "rustfmt.toml"), Action::Unchanged);
    assert_eq!(action(&plan, "Makefile"), Action::Update);
    assert_eq!(action(&plan, "deny.toml"), Action::Conflict);
    assert_eq!(action(&plan, "clippy.toml"), Action::Conflict);
    assert_eq!(action(&plan, ".dockerignore"), Action::New);
    assert_eq!(action(&plan, "README.md"), Action::User);
    assert_eq!(plan.changes(), 4, "{plan}");
    let paths: Vec<_> = plan.files.iter().map(|f| f.path.clone()).collect();
    let mut sorted = paths.clone();
    sorted.sort();
    assert_eq!(paths, sorted);

    // --apply writes update and new only; the refreshed record matches disk.
    let mut m = manifest;
    let written = apply(dir, &plan, &next, &[], &mut m).unwrap();
    assert_eq!(written, [".dockerignore", "Makefile"]);
    assert_eq!(
        fs::read_to_string(dir.join("deny.toml")).unwrap(),
        "# mine\n"
    );
    assert_eq!(
        fs::read_to_string(dir.join("README.md")).unwrap(),
        "# mine\n"
    );
    assert_eq!(m.files["rustfmt.toml"], mbr_gen::manifest::hash(&rustfmt));

    // --take writes the named conflict and user files.
    let take = ["deny.toml".to_owned(), "README.md".to_owned()];
    let written = apply(dir, &plan, &next, &take, &mut m).unwrap();
    assert!(written.contains(&"deny.toml".to_owned()) && written.contains(&"README.md".to_owned()));
    assert!(
        fs::read_to_string(dir.join("deny.toml"))
            .unwrap()
            .ends_with("# v2\n")
    );
    assert!(!written.contains(&"clippy.toml".to_owned()));
}

#[test]
fn adopt_records_disk_hashes_and_writes_nothing_else() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let spec = common::spec(Kind::Service, &[]);
    let manifest = common::generate(dir, &spec);
    fs::write(dir.join("Makefile"), "# mine\n").unwrap();
    let before: Vec<_> = walk(dir);

    let adopted = adopt(dir, &manifest, &rendered(&spec)).unwrap();
    adopted.save(dir).unwrap();
    assert_eq!(walk(dir), before, "only mbr.toml changes");
    let reloaded = Manifest::load(dir).unwrap();
    assert_eq!(
        reloaded.files["Makefile"],
        mbr_gen::manifest::hash(b"# mine\n")
    );
    // The local edit is now the baseline: a template change is an update, not a conflict.
    let next = bumped(rendered(&spec), "Makefile", "# v2\n");
    let plan = plan_sync(dir, &reloaded, &next).unwrap();
    assert_eq!(action(&plan, "Makefile"), Action::Update);
}

fn walk(dir: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else if p.file_name().unwrap() != "mbr.toml" {
                out.push((p.display().to_string(), fs::read(&p).unwrap()));
            }
        }
    }
    out.sort();
    out
}
