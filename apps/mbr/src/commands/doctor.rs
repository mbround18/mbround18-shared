//! `mbr doctor`: every tool `mbr` knows, its version and its support status.

use std::io::Write as _;

use mbr_mcp_clap::{HandlerResult, Output};
use mbr_mcp_runner::SystemRunner;
use mbr_toolchain::{SystemClock, Tool, doctor};

use crate::cli::DoctorArgs;
use crate::error::StrictWarnings;
use crate::feeds::Feed;

pub(super) async fn run(args: DoctorArgs, out: &mut Output) -> HandlerResult {
    let feed = Feed::new(args.offline)?;
    let reports = doctor(
        &Tool::ALL,
        &SystemRunner,
        &feed,
        &SystemClock,
        args.rust_max_behind,
    )
    .await;
    let json = serde_json::to_value(&reports)?;
    if args.json {
        writeln!(out, "{}", serde_json::to_string_pretty(&json)?)?;
    } else {
        let rows: Vec<[String; 4]> = reports
            .iter()
            .map(|r| {
                [
                    r.tool.to_string(),
                    r.version
                        .as_ref()
                        .map_or_else(|| "-".to_owned(), ToString::to_string),
                    r.source.clone().unwrap_or_else(|| "-".to_owned()),
                    r.message.clone(),
                ]
            })
            .collect();
        let width = |i: usize| rows.iter().map(|r| r[i].len()).max().unwrap_or(0);
        let (w0, w1, w2) = (width(0), width(1), width(2));
        for [tool, version, source, message] in &rows {
            let line = format!("{tool:w0$}  {version:w1$}  {source:w2$}  {message}");
            writeln!(out, "{}", line.trim_end())?;
        }
    }
    out.set_structured(serde_json::json!({ "tools": json }));
    let warnings = reports.iter().filter(|r| r.is_warning()).count();
    if args.strict && warnings > 0 {
        return Err(StrictWarnings { count: warnings }.into());
    }
    Ok(())
}
