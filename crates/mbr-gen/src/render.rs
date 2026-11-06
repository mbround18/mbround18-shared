//! Rendering a [`TemplateSet`] for a [`ProjectSpec`].

use std::collections::BTreeSet;
use std::path::{Component, Path};

use minijinja::syntax::SyntaxConfig;
use minijinja::{Environment, UndefinedBehavior, Value};
use serde_json::json;

use crate::templates::{Owner, TemplateSet};
use crate::{Error, ProjectSpec, Result};

/// One output file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rendered {
    /// Path relative to the project root, `/`-separated.
    pub dest: String,
    /// File contents.
    pub bytes: Vec<u8>,
    /// Ownership after the first render.
    pub owner: Owner,
}

/// The template context for `spec`, as JSON (also used by tests and `--json`).
#[must_use]
pub fn context(spec: &ProjectSpec) -> serde_json::Value {
    let v = &spec.versions;
    json!({
        "name": spec.name,
        "snake": spec.snake(),
        "title": title(&spec.name),
        "kind": spec.kind.as_str(),
        "with": spec.with.iter().map(|c| c.as_str()).collect::<Vec<_>>(),
        "license": spec.license.as_str(),
        "license_spdx": spec.license.spdx(),
        "versions": {
            "rust": v.rust.to_string(),
            "rust_minor": format!("{}.{}", v.rust.major, v.rust.minor.unwrap_or(0)),
            "node": v.node.as_ref().map(ToString::to_string),
            "node_major": v.node.as_ref().map(|n| n.major),
            "pnpm": v.pnpm.as_ref().map(ToString::to_string),
        },
        "mbr": { "source": spec.mbr.kind(), "display": spec.mbr.to_string() },
        "mbr_version": crate::MBR_VERSION,
        "date": spec.date.to_string(),
        "year": spec.date.year(),
        "pin_toolchain": spec.pin_toolchain,
        "has_binary": spec.kind.has_binary(),
        "is_server": spec.kind.is_server(),
    })
}

fn title(name: &str) -> String {
    name.split(['-', '_'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next().map_or_else(String::new, |f| {
                f.to_uppercase().collect::<String>() + c.as_str()
            })
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn environment(spec: &ProjectSpec) -> Result<Environment<'static>> {
    let mut env = Environment::new();
    env.set_undefined_behavior(UndefinedBehavior::Strict);
    let syntax = SyntaxConfig::builder()
        .trim_blocks(true)
        .lstrip_blocks(true)
        .keep_trailing_newline(true)
        .build()
        .map_err(|e| Error::template("<syntax>", e))?;
    env.set_syntax(syntax);
    let mbr = spec.mbr.clone();
    env.add_function("mbr_dep", move |krate: &str| mbr.dependency_line(krate));
    let mbr = spec.mbr.clone();
    env.add_function("mbr_install", move |bin: &str| mbr.install_args(bin));
    env.add_filter("snake", |s: &str| s.replace('-', "_"));
    Ok(env)
}

/// Render every file of `set` whose `when` holds for `spec`, sorted by destination.
///
/// # Errors
///
/// [`Error::Template`] for a template, `when` or destination that fails to render, a
/// destination outside the project, or two entries rendering to the same path.
pub fn render(set: &TemplateSet, spec: &ProjectSpec) -> Result<Vec<Rendered>> {
    let mut env = environment(spec)?;
    let ctx = Value::from(minijinja::value::Serde(context(spec)));
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for file in &set.files {
        if let Some(when) = &file.when {
            let expr = env
                .compile_expression(when)
                .map_err(|e| Error::template(&file.src, format!("when: {e}")))?;
            let keep = expr
                .eval(&ctx)
                .map_err(|e| Error::template(&file.src, format!("when: {e}")))?
                .is_true();
            if !keep {
                continue;
            }
        }
        let mut replace = Vec::with_capacity(file.replace.len());
        for (needle, with) in &file.replace {
            let value = env
                .render_str(with, &ctx)
                .map_err(|e| Error::template(&file.src, format!("replace {needle}: {e}")))?;
            replace.push((needle.as_str(), value));
        }
        let mut dest = env
            .render_str(&file.dest_template(), &ctx)
            .map_err(|e| Error::template(&file.src, format!("dest: {e}")))?;
        for (needle, value) in &replace {
            dest = dest.replace(needle, value);
        }
        check_dest(&file.src, &dest)?;
        if !seen.insert(dest.clone()) {
            return Err(Error::template(
                &file.src,
                format!("duplicate destination {dest}"),
            ));
        }
        let raw = set.read(&file.src)?;
        let bytes = if file.is_template() {
            let src = String::from_utf8(raw).map_err(|e| Error::template(&file.src, e))?;
            env.add_template_owned(file.src.clone(), src)
                .map_err(|e| Error::template(&file.src, e))?;
            let tmpl = env
                .get_template(&file.src)
                .map_err(|e| Error::template(&file.src, e))?;
            tmpl.render(&ctx)
                .map_err(|e| Error::template(&file.src, detail(&e)))?
                .into_bytes()
        } else if file.replace.is_empty() {
            raw
        } else {
            let mut text = String::from_utf8(raw).map_err(|e| Error::template(&file.src, e))?;
            for (needle, value) in &replace {
                text = text.replace(needle, value);
            }
            text.into_bytes()
        };
        out.push(Rendered {
            dest,
            bytes,
            owner: file.owner,
        });
    }
    out.sort_by(|a, b| a.dest.cmp(&b.dest));
    Ok(out)
}

fn detail(e: &minijinja::Error) -> String {
    let mut s = e.to_string();
    if let Some(line) = e.line() {
        s = format!("line {line}: {s}");
    }
    s
}

fn check_dest(src: &str, dest: &str) -> Result<()> {
    let ok = !dest.is_empty()
        && Path::new(dest)
            .components()
            .all(|c| matches!(c, Component::Normal(_)));
    if ok {
        Ok(())
    } else {
        Err(Error::template(src, format!("unsafe destination {dest:?}")))
    }
}

#[cfg(test)]
mod tests {
    use super::title;

    #[test]
    fn titles() {
        assert_eq!(title("my-app_x"), "My App X");
    }
}
