//! Read, merge and atomically rewrite a config file.

use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use mbr_config::ProcessEnv;
use serde::Serialize;
use serde_json::{Map, Value, ser::PrettyFormatter};

use crate::{Changed, Entry, Error, Result, Target};

const SERVERS: &str = "mcpServers";

/// Merge `entry` into `target`'s config file (path from [`Target::resolve_path`] over the
/// process environment).
///
/// # Errors
///
/// [`Error::NoHome`], [`Error::Config`] or [`Error::Io`]; the file is untouched on error.
pub fn install(entry: &Entry, target: Target) -> Result<Changed> {
    install_at(entry, &target.resolve_path(&ProcessEnv)?)
}

/// Remove `name` from `target`'s config file.
///
/// # Errors
///
/// As [`install`].
pub fn uninstall(name: &str, target: Target) -> Result<Changed> {
    uninstall_at(name, &target.resolve_path(&ProcessEnv)?)
}

/// [`install`] into an explicit path. A missing file (and its parent directories) is created.
///
/// # Errors
///
/// [`Error::Config`] when the file is not a JSON object or `mcpServers` is not an object;
/// [`Error::Io`] when it cannot be read or replaced.
pub fn install_at(entry: &Entry, path: &Path) -> Result<Changed> {
    let value = serde_json::to_value(entry).map_err(|e| Error::Config {
        path: path.to_owned(),
        reason: e.to_string(),
    })?;
    edit(path, |servers| {
        match servers.get(&entry.name) {
            Some(existing) if *existing == value => return Changed::Unchanged,
            Some(_) => {
                servers.insert(entry.name.clone(), value);
                return Changed::Updated;
            }
            None => {}
        }
        servers.insert(entry.name.clone(), value);
        Changed::Added
    })
}

/// [`uninstall`] from an explicit path. A missing file is [`Changed::Unchanged`].
///
/// # Errors
///
/// As [`install_at`].
pub fn uninstall_at(name: &str, path: &Path) -> Result<Changed> {
    edit(path, |servers| {
        // `shift_remove` keeps the order of the servers that follow.
        if servers.shift_remove(name).is_some() {
            Changed::Removed
        } else {
            Changed::Unchanged
        }
    })
}

fn io_err(path: &Path) -> impl FnOnce(io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_owned(),
        source,
    }
}

fn config_err(path: &Path, reason: impl Into<String>) -> Error {
    Error::Config {
        path: path.to_owned(),
        reason: reason.into(),
    }
}

/// Write through a symlink rather than replacing it with a regular file.
fn resolve(path: &Path) -> Result<PathBuf> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => fs::canonicalize(path).map_err(io_err(path)),
        _ => Ok(path.to_owned()),
    }
}

fn edit(path: &Path, apply: impl FnOnce(&mut Map<String, Value>) -> Changed) -> Result<Changed> {
    let path = &resolve(path)?;
    let original = match fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(io_err(path)(e)),
    };

    let mut root = match &original {
        Some(text) => match serde_json::from_str::<Value>(text) {
            Ok(Value::Object(map)) => map,
            Ok(_) => return Err(config_err(path, "the top level is not a JSON object")),
            Err(e) => return Err(config_err(path, e.to_string())),
        },
        None => Map::new(),
    };

    let servers = root
        .entry(SERVERS)
        .or_insert_with(|| Value::Object(Map::new()));
    let Value::Object(servers) = servers else {
        return Err(config_err(path, "`mcpServers` is not an object"));
    };

    let changed = apply(servers);
    // A missing file only ever reaches here for an install: removing from `{}` is a no-op.
    if changed == Changed::Unchanged {
        return Ok(Changed::Unchanged);
    }

    let (indent, newline) = original
        .as_deref()
        .map_or(("  ", true), |t| (detect_indent(t), t.ends_with('\n')));
    let mut bytes = Vec::new();
    let mut ser = serde_json::Serializer::with_formatter(
        &mut bytes,
        PrettyFormatter::with_indent(indent.as_bytes()),
    );
    Value::Object(root)
        .serialize(&mut ser)
        .map_err(|e| config_err(path, e.to_string()))?;
    if newline {
        bytes.push(b'\n');
    }
    write_atomic(path, &bytes)?;
    Ok(changed)
}

/// Leading whitespace of the first indented line after the opening brace; two spaces if none.
fn detect_indent(text: &str) -> &str {
    text.lines()
        .skip(1)
        .map(|line| &line[..line.len() - line.trim_start_matches([' ', '\t']).len()])
        .find(|ws| !ws.is_empty())
        .unwrap_or("  ")
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = match path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_owned(),
        _ => PathBuf::from("."),
    };
    fs::create_dir_all(&dir).map_err(io_err(&dir))?;
    let file_name = path
        .file_name()
        .map_or_else(|| "config".into(), |n| n.to_string_lossy());
    let tmp = dir.join(format!(".{file_name}.tmp-{}", std::process::id()));
    let mode = fs::metadata(path).ok().map(|m| m.permissions());

    let result = (|| {
        let mut file = new_private_file(&tmp)?;
        file.write_all(bytes)?;
        if let Some(perms) = mode {
            file.set_permissions(perms)?;
        }
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(io_err(path)(e));
    }
    // Persist the rename itself; best effort, some filesystems refuse to open a directory.
    if let Ok(d) = fs::File::open(&dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

/// A fresh temp file that only the owner can read until the final mode is applied: the
/// entry's `env` may carry credentials.
fn new_private_file(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

#[cfg(test)]
mod tests {
    use super::detect_indent;

    #[test]
    fn indent_detection() {
        assert_eq!(detect_indent("{\n    \"a\": 1\n}\n"), "    ");
        assert_eq!(detect_indent("{\n\t\"a\": 1\n}\n"), "\t");
        assert_eq!(detect_indent("{\"a\": 1}"), "  ");
        assert_eq!(detect_indent("{}"), "  ");
    }
}
