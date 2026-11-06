//! `mbr sync`: compare the project with today's render and apply the safe changes.

use std::io::Write as _;

use mbr_gen::manifest::template_set_id;
use mbr_gen::{Action, Manifest, TemplateSet, adopt, apply, plan_sync, render};
use mbr_mcp_clap::{HandlerResult, Output};
use serde_json::json;

use crate::cli::SyncArgs;

pub(super) fn run(args: &SyncArgs, out: &mut Output) -> HandlerResult {
    let manifest = Manifest::load(&args.dir)?;
    let set = match &args.templates {
        Some(path) => TemplateSet::from_dir(path)?,
        None => TemplateSet::embedded()?,
    };
    let rendered = render(&set, &manifest.spec()?)?;

    if args.adopt {
        let mut adopted = adopt(&args.dir, &manifest, &rendered)?;
        adopted.project.template_set = template_set_id(set.revision);
        adopted.save(&args.dir)?;
        writeln!(
            out,
            "adopted {} generator-owned file(s); wrote mbr.toml",
            adopted.files.len()
        )?;
        return Ok(());
    }

    let plan = plan_sync(&args.dir, &manifest, &rendered)?;
    for path in &args.take {
        let takeable = plan
            .files
            .iter()
            .any(|f| &f.path == path && matches!(f.action, Action::Conflict | Action::User));
        if !takeable {
            return Err(
                format!("--take {path}: not a `conflict` or `user` file in this sync").into(),
            );
        }
    }
    let changed: Vec<_> = plan
        .files
        .iter()
        .filter(|f| f.action != Action::Unchanged)
        .collect();
    for f in &changed {
        writeln!(out, "{}  {}", f.action, f.path)?;
    }
    let count = plan.changes();
    if args.apply {
        let mut manifest = manifest;
        let written = apply(&args.dir, &plan, &rendered, &args.take, &mut manifest)?;
        manifest.project.template_set = template_set_id(set.revision);
        manifest.save(&args.dir)?;
        writeln!(out, "wrote {} file(s)", written.len())?;
        for f in changed
            .iter()
            .filter(|f| f.action == Action::Conflict && !args.take.contains(&f.path))
        {
            writeln!(
                out,
                "kept {}: edited locally; `--take {}` replaces it",
                f.path, f.path
            )?;
        }
    } else if count == 0 {
        writeln!(out, "0 changes")?;
    } else {
        writeln!(out, "{count} changes (run with --apply)")?;
    }
    out.set_structured(json!({
        "files": changed.iter().map(|f| json!({"path": f.path, "action": f.action.as_str()})).collect::<Vec<_>>(),
        "changes": count,
        "applied": args.apply,
    }));
    Ok(())
}
