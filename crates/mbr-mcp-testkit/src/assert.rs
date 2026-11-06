//! Assertions on what a server advertises.

use std::{fs, path::Path};

use rmcp::model::Tool;
use serde_json::{Map, Value};

use crate::{StdioClient, UPDATE_SNAPSHOTS_ENV};

/// Panics unless every name in `expected` is in the server's `tools/list`.
///
/// # Panics
///
/// With `tools not advertised: [..] (advertised: [..])`, or if `tools/list` fails.
#[track_caller]
pub fn assert_tools_advertised(client: &StdioClient, expected: &[&str]) {
    let tools = match client.tools() {
        Ok(tools) => tools,
        Err(e) => panic!("tools/list failed: {e}"),
    };
    let mut advertised: Vec<&str> = tools.iter().map(|t| t.name.as_ref()).collect();
    advertised.sort_unstable();
    let mut missing: Vec<&str> = expected
        .iter()
        .copied()
        .filter(|name| !advertised.contains(name))
        .collect();
    missing.sort_unstable();
    assert!(
        missing.is_empty(),
        "tools not advertised: {missing:?} (advertised: {advertised:?})"
    );
}

/// Compares the server's `tools/list` with the snapshot file at `path`; see
/// [`assert_tool_list_matches_snapshot`].
///
/// # Panics
///
/// On a mismatch, a missing file, or a failed `tools/list`.
#[track_caller]
pub fn assert_tools_match_snapshot(client: &StdioClient, path: impl AsRef<Path>) {
    match client.tools() {
        Ok(tools) => assert_tool_list_matches_snapshot(&tools, path),
        Err(e) => panic!("tools/list failed: {e}"),
    }
}

/// Compares `tools` (rendered by [`snapshot_json`]) with the file at `path`, printing a unified
/// diff on mismatch. With `MBR_UPDATE_SNAPSHOTS=1` the file is (re)written and the assertion
/// passes.
///
/// # Panics
///
/// On a mismatch, or when the file is missing and `MBR_UPDATE_SNAPSHOTS` is unset.
#[track_caller]
pub fn assert_tool_list_matches_snapshot(tools: &[Tool], path: impl AsRef<Path>) {
    let path = path.as_ref();
    let actual = snapshot_json(tools);
    if std::env::var(UPDATE_SNAPSHOTS_ENV).is_ok_and(|v| v == "1") {
        if let Some(dir) = path.parent()
            && let Err(e) = fs::create_dir_all(dir)
        {
            panic!("cannot create {}: {e}", dir.display());
        }
        if let Err(e) = fs::write(path, &actual) {
            panic!("cannot write snapshot {}: {e}", path.display());
        }
        return;
    }
    let Ok(expected) = fs::read_to_string(path) else {
        panic!(
            "snapshot {} is missing; create it with `{UPDATE_SNAPSHOTS_ENV}=1 cargo test`",
            path.display()
        );
    };
    if expected != actual {
        let diff = similar::TextDiff::from_lines(&expected, &actual)
            .unified_diff()
            .header(&path.display().to_string(), "tools/list")
            .to_string();
        panic!(
            "tools/list does not match snapshot {}; rerun with `{UPDATE_SNAPSHOTS_ENV}=1` if the change is intended\n{diff}",
            path.display()
        );
    }
}

/// The snapshot form of a tool list: a pretty-printed JSON array sorted by tool name, every
/// object's keys sorted, non-ASCII left unescaped, trailing newline.
#[must_use]
pub fn snapshot_json(tools: &[Tool]) -> String {
    let mut values: Vec<Value> = tools
        .iter()
        .map(|t| serde_json::to_value(t).map_or(Value::Null, sort_keys))
        .collect();
    values.sort_by(|a, b| name_of(a).cmp(name_of(b)));
    let mut out = serde_json::to_string_pretty(&Value::Array(values)).unwrap_or_default();
    out.push('\n');
    out
}

fn name_of(tool: &Value) -> &str {
    tool.get("name").and_then(Value::as_str).unwrap_or_default()
}

/// Rebuilds every object with its keys in sorted order, so the output does not depend on
/// whether `serde_json`'s `preserve_order` feature is on somewhere in the build.
fn sort_keys(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> = map.into_iter().collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Object(
                entries
                    .into_iter()
                    .map(|(k, v)| (k, sort_keys(v)))
                    .collect::<Map<_, _>>(),
            )
        }
        Value::Array(items) => Value::Array(items.into_iter().map(sort_keys).collect()),
        other => other,
    }
}
