//! Tool arguments to argv, and parsing argv the way the CLI would but without env vars
//! (research R3).

use std::ffi::OsString;

use clap::{Command, CommandFactory, FromArgMatches};
use serde_json::Value;

use crate::bridge::ToolSpec;
use crate::schema::{ArgKind, ArgSpec, JsonObject, ValueType};
use crate::{Error, Result};

/// The argv a shell user would type for this call:
/// `[bin, root args…, path[0], its args…, …, positionals…, "--", last…]`.
///
/// Booleans appear only when they differ from the default, counts repeat the flag, arrays
/// repeat the option, and every value is its own element. `null` counts as absent.
///
/// # Errors
///
/// [`Error::Args`] for a property the tool does not have, or a value of the wrong JSON type.
pub fn argv_for(spec: &ToolSpec, input: &JsonObject) -> Result<Vec<String>> {
    if let Some(unknown) = input
        .keys()
        .find(|k| !spec.args.iter().any(|a| &a.id == *k))
    {
        let names: Vec<&str> = spec.args.iter().map(|a| a.id.as_str()).collect();
        return Err(Error::Args(if names.is_empty() {
            format!("unknown argument \"{unknown}\"; this tool takes no arguments")
        } else {
            format!(
                "unknown argument \"{unknown}\"; expected one of: {}",
                names.join(", ")
            )
        }));
    }
    let given = |a: &ArgSpec| input.get(&a.id).filter(|v| !v.is_null());
    let mut argv = vec![spec.bin.clone()];
    let mut trailing = Vec::new();
    for level in 0..=spec.path.len() {
        if level > 0 {
            argv.push(spec.path[level - 1].clone());
        }
        let here = || spec.args.iter().filter(move |a| a.level == level);
        for arg in here().filter(|a| a.positional_index.is_none()) {
            if let Some(v) = given(arg) {
                push_option(&mut argv, arg, v)?;
            }
        }
        let mut positionals: Vec<&ArgSpec> =
            here().filter(|a| a.positional_index.is_some()).collect();
        positionals.sort_by_key(|a| a.positional_index);
        for arg in positionals {
            if let Some(v) = given(arg) {
                let target = if arg.last { &mut trailing } else { &mut argv };
                target.extend(values(arg, v)?);
            }
        }
    }
    if !trailing.is_empty() {
        argv.push("--".to_owned());
        argv.extend(trailing);
    }
    Ok(argv)
}

/// `-s` or `--long` for a named arg.
fn push_option(argv: &mut Vec<String>, arg: &ArgSpec, v: &Value) -> Result<()> {
    let flag = arg.flag();
    match &arg.kind {
        ArgKind::Flag { default } => {
            let b = v.as_bool().ok_or_else(|| wrong_type(arg, "a boolean"))?;
            if b != *default {
                argv.push(flag);
            }
        }
        ArgKind::Count => {
            let n = v
                .as_u64()
                .ok_or_else(|| wrong_type(arg, "a non-negative integer"))?;
            argv.extend(std::iter::repeat_n(flag, usize::try_from(n).unwrap_or(0)));
        }
        ArgKind::Value(_) | ArgKind::Many(_) => {
            for value in values(arg, v)? {
                argv.push(flag.clone());
                argv.push(value);
            }
        }
    }
    Ok(())
}

/// The value(s) of a valued argument as strings.
fn values(arg: &ArgSpec, v: &Value) -> Result<Vec<String>> {
    match &arg.kind {
        ArgKind::Value(vt) => Ok(vec![scalar(arg, vt, v)?]),
        ArgKind::Many(vt) => v
            .as_array()
            .ok_or_else(|| wrong_type(arg, "an array"))?
            .iter()
            .map(|item| scalar(arg, vt, item))
            .collect(),
        ArgKind::Flag { .. } | ArgKind::Count => Err(wrong_type(arg, "a value")),
    }
}

fn scalar(arg: &ArgSpec, vt: &ValueType, v: &Value) -> Result<String> {
    match vt {
        ValueType::String | ValueType::Path | ValueType::Enum(_) => v
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| wrong_type(arg, "a string")),
        ValueType::Integer { .. } => match v {
            Value::Number(n) if n.is_i64() || n.is_u64() => Ok(n.to_string()),
            _ => Err(wrong_type(arg, "an integer")),
        },
        ValueType::Number => match v {
            Value::Number(n) => Ok(n.to_string()),
            _ => Err(wrong_type(arg, "a number")),
        },
    }
}

fn wrong_type(arg: &ArgSpec, expected: &str) -> Error {
    Error::Args(format!("argument \"{}\" must be {expected}", arg.id))
}

/// Parses `argv` as `C` would, except that no argument reads its `env` var: a tool call's
/// result never depends on the server's environment.
///
/// # Errors
///
/// clap's error for argv the CLI would reject.
pub fn parse_without_env<C>(
    argv: impl IntoIterator<Item = impl Into<OsString> + Clone>,
) -> Result<C, clap::Error>
where
    C: CommandFactory + FromArgMatches,
{
    let mut cmd = without_env(C::command());
    let matches = cmd.try_get_matches_from_mut(argv)?;
    C::from_arg_matches(&matches).map_err(|e| e.format(&mut cmd))
}

fn without_env(cmd: Command) -> Command {
    let cmd = cmd.mut_args(|a| a.env(None));
    #[allow(
        clippy::needless_collect,
        reason = "mut_subcommand consumes cmd, so the names cannot borrow it"
    )]
    let names: Vec<String> = cmd
        .get_subcommands()
        .map(|c| c.get_name().to_owned())
        .collect();
    names
        .into_iter()
        .fold(cmd, |cmd, name| cmd.mut_subcommand(name, without_env))
}

/// clap's message without ANSI escapes, the `Usage:` block or the `--help` hint.
#[must_use]
pub fn render_clap_error(err: &clap::Error) -> String {
    let text = strip_ansi(&err.render().to_string());
    let mut out = Vec::new();
    let mut in_usage = false;
    for line in text.lines() {
        if line.starts_with("Usage:") {
            in_usage = true;
            continue;
        }
        if in_usage {
            if line.trim().is_empty() {
                in_usage = false;
            }
            continue;
        }
        if line.starts_with("For more information, try") {
            continue;
        }
        out.push(line);
    }
    out.join("\n").trim().to_owned()
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for c in chars.by_ref() {
                    if c.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}
