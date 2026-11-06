//! The committed `tools/list` fixtures are already in snapshot form, so a sibling repo that
//! copies one and calls `assert_tools_match_snapshot` compares like with like (rmcp's `Tool`
//! round-trips them without adding or dropping fields).
#![allow(clippy::unwrap_used)]

use mbr_mcp_testkit::snapshot_json;
use rmcp::model::Tool;

fn round_trips(name: &str) {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let file = std::fs::read_to_string(&path).unwrap();
    let mut tools: Vec<Tool> = serde_json::from_str(&file).unwrap();
    tools.reverse();
    let rendered = snapshot_json(&tools);
    if rendered != file {
        let diff = similar_lines(&file, &rendered);
        panic!("{name} is not in snapshot form:\n{diff}");
    }
}

fn similar_lines(a: &str, b: &str) -> String {
    a.lines()
        .zip(b.lines())
        .enumerate()
        .filter(|(_, (x, y))| x != y)
        .take(5)
        .map(|(i, (x, y))| format!("line {}: -{x}\n          +{y}", i + 1))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn dockerops_fixture() {
    round_trips("dockerops-tools.json");
}

#[test]
fn fileops_fixture() {
    round_trips("fileops-tools.json");
}

#[test]
fn gitops_fixture() {
    round_trips("gitops-tools.json");
}
