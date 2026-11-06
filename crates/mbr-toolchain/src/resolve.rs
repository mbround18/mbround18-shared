//! [`resolve`]: pick the version a generated project should target.

use time::Date;

use crate::{Detected, Error, Policy, Releases, Result, Status, Version, judge};

/// Options for [`resolve`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResolveOptions {
    /// Use the newest LTS line when the system's is not LTS (or the tool is missing).
    pub prefer_lts: bool,
    /// Fail instead of warning when the system version is end of life or too far behind.
    pub strict: bool,
    /// Rust's warn threshold, in releases behind stable.
    pub rust_max_behind: u32,
}

impl Default for ResolveOptions {
    fn default() -> Self {
        Self {
            prefer_lts: false,
            strict: false,
            rust_max_behind: Policy::DEFAULT_RUST_MAX_BEHIND,
        }
    }
}

/// Where a [`Choice`] came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChoiceSource {
    /// The version installed on this machine.
    System,
    /// The newest LTS (or newest) line from release data.
    Lts,
}

/// The version to target, with anything the user should hear about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    /// The version.
    pub version: Version,
    /// Where it came from.
    pub source: ChoiceSource,
    /// Warnings to print.
    pub warnings: Vec<String>,
}

/// Prefer the system version; with `prefer_lts`, move a non-LTS (or missing) tool to the newest
/// LTS line.
///
/// # Errors
///
/// [`Error::Strict`] when `strict` and the status is a warning; [`Error::Missing`] when the tool
/// is missing and `prefer_lts` is off (or there is no release data to stand in).
pub fn resolve(
    detected: &Detected,
    releases: &Releases,
    opts: ResolveOptions,
    today: Date,
) -> Result<Choice> {
    let tool = detected.tool;
    let status = judge(
        detected,
        releases,
        Policy::for_tool(tool, opts.rust_max_behind),
        today,
    );
    let fallback = || {
        releases
            .newest_lts(today)
            .or_else(|| releases.newest())
            .and_then(|l| l.latest.or_else(|| l.version()))
    };
    match (&status, detected.version) {
        (Status::Missing { .. }, _) | (_, None) => {
            fallback().filter(|_| opts.prefer_lts).map_or_else(
                || {
                    Err(Error::Missing {
                        tool,
                        hint: tool.install_hint(),
                    })
                },
                |version| {
                    Ok(Choice {
                        version,
                        source: ChoiceSource::Lts,
                        warnings: vec![format!(
                            "{} is not installed; targeting {version}",
                            tool.display_name()
                        )],
                    })
                },
            )
        }
        (Status::NotLts { .. } | Status::EndOfLife { .. }, Some(system)) if opts.prefer_lts => {
            match fallback() {
                Some(version) if version.major != system.major => Ok(Choice {
                    version,
                    source: ChoiceSource::Lts,
                    warnings: vec![format!(
                        "system {} {} does not satisfy the chosen LTS {}",
                        tool.display_name(),
                        system.line(tool.line_shape()),
                        version.line(tool.line_shape()),
                    )],
                }),
                _ => system_choice(&status, system, opts),
            }
        }
        (_, Some(system)) => system_choice(&status, system, opts),
    }
}

fn system_choice(status: &Status, version: Version, opts: ResolveOptions) -> Result<Choice> {
    if status.is_warning() {
        if opts.strict {
            let tool = match status {
                Status::NotLts { tool, .. }
                | Status::Behind { tool, .. }
                | Status::EndOfLife { tool, .. } => *tool,
                _ => crate::Tool::Rustc,
            };
            return Err(Error::Strict {
                tool,
                status: status.to_string(),
            });
        }
        return Ok(Choice {
            version,
            source: ChoiceSource::System,
            warnings: vec![status.to_string()],
        });
    }
    Ok(Choice {
        version,
        source: ChoiceSource::System,
        warnings: Vec::new(),
    })
}
