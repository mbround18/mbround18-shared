//! T012: choosing a version, and `doctor`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{At, TODAY, eol};
use mbr_mcp_runner::ScriptedRunner;
use mbr_toolchain::{
    ChoiceSource, Detected, EmbeddedFeed, Error, ResolveOptions, Status, Tool, doctor, resolve,
};

fn node(v: &str) -> Detected {
    Detected::with_version(Tool::Node, v.parse().unwrap())
}

const LTS: ResolveOptions = ResolveOptions {
    prefer_lts: true,
    strict: false,
    rust_max_behind: 3,
};
const PLAIN: ResolveOptions = ResolveOptions {
    prefer_lts: false,
    strict: false,
    rust_max_behind: 3,
};

#[test]
fn system_lts_is_kept() {
    let c = resolve(&node("26.13.0"), &eol("nodejs"), LTS, TODAY).unwrap();
    assert_eq!(c.version.to_string(), "26.13.0");
    assert_eq!(c.source, ChoiceSource::System);
    assert_eq!(c.warnings, Vec::<String>::new());
}

#[test]
fn non_lts_system_moves_to_lts_when_preferred() {
    let c = resolve(&node("25.9.0"), &eol("nodejs"), LTS, TODAY).unwrap();
    assert_eq!(c.source, ChoiceSource::Lts);
    assert_eq!(c.version.line(mbr_toolchain::LineShape::Major), "26");
    assert_eq!(
        c.warnings,
        ["system node 25 does not satisfy the chosen LTS 26"]
    );

    let c = resolve(&node("25.9.0"), &eol("nodejs"), PLAIN, TODAY).unwrap();
    assert_eq!(c.source, ChoiceSource::System);
    assert_eq!(c.version.to_string(), "25.9.0");
    assert_eq!(c.warnings, ["node 25 reached end of life on 2026-06-01"]);
}

#[test]
fn strict_rejects_warnings() {
    let strict = ResolveOptions {
        strict: true,
        ..PLAIN
    };
    let err = resolve(&node("20.19.0"), &eol("nodejs"), strict, TODAY).unwrap_err();
    assert!(
        matches!(
            err,
            Error::Strict {
                tool: Tool::Node,
                ..
            }
        ),
        "{err:?}"
    );
}

#[test]
fn missing_tool() {
    let c = resolve(&Detected::missing(Tool::Node), &eol("nodejs"), LTS, TODAY).unwrap();
    assert_eq!(c.version.to_string(), "26.13.0");
    assert_eq!(c.warnings, ["node is not installed; targeting 26.13.0"]);

    let err = resolve(&Detected::missing(Tool::Node), &eol("nodejs"), PLAIN, TODAY).unwrap_err();
    assert!(matches!(
        err,
        Error::Missing {
            tool: Tool::Node,
            ..
        }
    ));
    assert!(err.to_string().contains(Tool::Node.install_hint()), "{err}");
}

#[tokio::test]
async fn doctor_reports_each_tool() {
    let runner = ScriptedRunner::new()
        .ok(&["rustc"], "rustc 1.96.0 (x 2026-07-01)")
        .ok(&["node"], "v26.13.0");
    let clock = At(TODAY.midnight().assume_utc());
    let reports = doctor(
        &[Tool::Rustc, Tool::Node, Tool::Sops],
        &runner,
        &EmbeddedFeed,
        &clock,
        3,
    )
    .await;
    assert!(matches!(reports[0].status, Status::Behind { .. }));
    assert!(reports[0].is_warning());
    assert!(matches!(reports[1].status, Status::Supported { .. }));
    assert_eq!(reports[2].status, Status::Missing { tool: Tool::Sops });
    assert!(!reports[2].is_warning());

    let json = serde_json::to_value(&reports).unwrap();
    assert_eq!(json[0]["tool"], "rustc");
    assert_eq!(json[0]["version"], "1.96.0");
    assert_eq!(json[0]["status"], "behind");
    assert_eq!(json[0]["source"], "embedded snapshot 2026-11-06");
    assert_eq!(json[1]["message"], "ok (LTS, active until 2027-10-27)");
    assert!(json[2]["version"].is_null());
}
