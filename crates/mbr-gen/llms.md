## Purpose
The project generator engine behind `mbr`. A `ProjectSpec { name, kind: Kind, with: BTreeSet<Capability>, license, versions: Versions { rust, node, pnpm }, mbr: MbrSource, date, pin_toolchain }` is checked by `spec.validate()` (name rules via `validate_name`; capabilities against `Capability::allowed_for(kind)`, giving `Error::Incompatible` with the allowed list; `outbox` adds `postgres` and `nats`; `Kind::Web` adds `web`). `render(&TemplateSet, &spec) -> Vec<Rendered { dest, bytes, owner }>` runs the minijinja templates (`TemplateSet::embedded()` compiled in, or `TemplateSet::from_dir(dir)` with its `set.toml`). `plan_new(dir, &rendered, force)` gives a `FilePlan` of `create`/`overwrite` rows (a non-empty target without `force` is an error); `apply(dir, &plan, &rendered, take, &mut manifest)` writes atomically and records the SHA-256 of each generator-owned file. `Manifest` is `mbr.toml` (`load`, `save`, `to_toml`, `spec()`, `project.template_set` from `manifest::template_set_id(revision)`). `plan_sync(dir, &manifest, &rendered)` classifies every file as `unchanged`, `update` (generator-owned, unedited), `conflict` (generator-owned, edited), `new` or `user`; `FilePlan::changes()` counts the non-unchanged rows. `adopt` re-records hashes as the files are now. `add(dir, &manifest, cap, &set) -> Addition { spec, plan, rendered, manifest }` turns on one capability, merging into user-owned `Cargo.toml` and `compose.yaml` in place (`edit`: keys and services added, none removed) and keeping any other edited file.

## When not to use
- Do not use it for terminal output, prompts or network access: it does none. `apps/mbr` owns the CLI, toolchain detection and version resolution.
- Do not edit a generated project's user-owned files through it after `new`; only `add` merges, and only `Cargo.toml` and `compose.yaml`.
- Do not change rendered output without bumping `revision` in `templates/set.toml`; `sync` uses it to say the project is behind.

## Features
None. Templates live in `templates/` (`common/`, `kind/<kind>/`, `cap/<cap>/`) and are embedded with `include_dir`. Each `[[file]]` in `set.toml` has `src` (`.j2` renders, else verbatim; a trailing `/` takes a tree), `dest`, `when` (a minijinja expression over `render::context(&spec)`), `owner` (`generator` or `user`) and `replace` (placeholder to template, for files shared verbatim with the repo's `templates/`, guarded by `tests/shared_templates.rs`).

## Environment
None. The generation date is `spec.date`, so output is reproducible.

## Wiring example
```rust
use mbr_gen::{Capability, Kind, Manifest, ProjectSpec, TemplateSet, add, apply, plan_new, plan_sync, render};

let set = TemplateSet::embedded()?;
let spec = ProjectSpec { name: "roanoke".into(), kind: Kind::Service, with: [Capability::Postgres].into(), ..base }.validate()?;
let rendered = render(&set, &spec)?;
let plan = plan_new(&dir, &rendered, false)?;
for row in &plan.files { println!("{row}"); }            // `create  Cargo.toml  1.2 KiB`
let mut manifest = Manifest::new(&spec, set.revision);
apply(&dir, &plan, &rendered, &[], &mut manifest)?;
manifest.save(&dir)?;

// Later: sync against today's templates.
let manifest = Manifest::load(&dir)?;
let plan = plan_sync(&dir, &manifest, &render(&set, &manifest.spec()?)?)?;
println!("{} changes", plan.changes());

// Turn on a capability.
let a = add(&dir, &manifest, Capability::Nats, &set)?;
```

## Test adapter
None needed: every function takes the target directory, so tests use `tempfile::tempdir()`. `ProjectSpec.date` and `Versions` are plain values, so snapshots (`tests/snapshots`) are stable. `TemplateSet::from_dir` on a copied, edited template tree exercises `sync` against a newer template revision.
