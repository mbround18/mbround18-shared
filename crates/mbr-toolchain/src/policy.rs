//! [`Policy`] and [`judge`]: an installed version against release data on a given day.

use time::Date;

use crate::{Detected, Releases, Status, Tool, Version};

/// How a tool's versions are judged (research R9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    /// Prefer LTS lines; warn on non-LTS and end-of-life lines (Node).
    Lts,
    /// Any line still in support is fine (Postgres, Kubernetes, Docker).
    Supported,
    /// Only the latest stable is supported; warn at `max_behind` minor releases behind (Rust).
    LatestStable {
        /// Warn when this many or more releases behind.
        max_behind: u32,
    },
    /// Warn on any major older than the newest (pnpm, GitHub-released tools).
    LatestMajor,
}

impl Policy {
    /// Default for [`Policy::LatestStable`]: warn at 3 releases behind (about 18 weeks).
    pub const DEFAULT_RUST_MAX_BEHIND: u32 = 3;

    /// The policy for `tool`, with `rust_max_behind` for rustc and cargo.
    #[must_use]
    pub const fn for_tool(tool: Tool, rust_max_behind: u32) -> Self {
        match tool {
            Tool::Node => Self::Lts,
            Tool::Psql | Tool::Kubectl | Tool::Docker => Self::Supported,
            Tool::Rustc | Tool::Cargo => Self::LatestStable {
                max_behind: rust_max_behind,
            },
            _ => Self::LatestMajor,
        }
    }
}

/// Judge `detected` against `releases` under `policy` on `today`.
#[must_use]
pub fn judge(detected: &Detected, releases: &Releases, policy: Policy, today: Date) -> Status {
    let tool = detected.tool;
    if !detected.present {
        return Status::Missing { tool };
    }
    let Some(version) = detected.version else {
        return Status::Unknown {
            reason: format!("could not read a version from {:?}", detected.raw),
        };
    };
    let line_name = version.line(tool.line_shape());
    let Some(line) = releases.line_of(&version) else {
        return no_line(tool, version, line_name, releases, policy);
    };
    let name = line.name.clone();
    if let Policy::LatestStable { max_behind } = policy {
        return latest_stable(tool, version, name, releases, max_behind);
    }
    if let Some(since) = line.eol.filter(|_| line.is_eol(today)) {
        return Status::EndOfLife {
            tool,
            line: name,
            since,
        };
    }
    match policy {
        Policy::Lts if !line.is_lts(today) => Status::NotLts {
            tool,
            line: name,
            newest_lts: releases
                .newest_lts(today)
                .map_or_else(|| "unknown".to_owned(), |l| l.name.clone()),
        },
        Policy::Lts => match (line.active_until, line.eol) {
            (Some(active), Some(eol)) if active <= today => Status::Maintenance { until: eol },
            (Some(active), _) => Status::Supported {
                note: format!("LTS, active until {active}"),
            },
            _ => Status::Supported {
                note: "LTS".to_owned(),
            },
        },
        Policy::LatestMajor => {
            let newest = releases.newest().and_then(crate::Line::version);
            match newest {
                Some(n) if n.major > version.major || (n.major == 0 && n.minor > version.minor) => {
                    Status::Behind {
                        tool,
                        line: name,
                        releases: majors_behind(version, n),
                        latest: n.to_string(),
                    }
                }
                _ => Status::Supported {
                    note: "latest major".to_owned(),
                },
            }
        }
        _ => Status::Supported {
            note: line.eol.map_or_else(
                || "supported".to_owned(),
                |eol| format!("supported until {eol}"),
            ),
        },
    }
}

const fn majors_behind(v: Version, newest: Version) -> u64 {
    if newest.major == 0 {
        match (newest.minor, v.minor) {
            (Some(n), Some(m)) => n.saturating_sub(m),
            _ => 1,
        }
    } else {
        newest.major.saturating_sub(v.major)
    }
}

fn latest_stable(
    tool: Tool,
    version: Version,
    line: String,
    releases: &Releases,
    max_behind: u32,
) -> Status {
    let Some(newest) = releases.newest().and_then(crate::Line::version) else {
        return Status::Unknown {
            reason: "no release data".to_owned(),
        };
    };
    let behind = if newest.major == version.major {
        newest
            .minor
            .unwrap_or(0)
            .saturating_sub(version.minor.unwrap_or(0))
    } else {
        u64::MAX
    };
    if behind == 0 {
        Status::Supported {
            note: "latest stable".to_owned(),
        }
    } else if behind >= u64::from(max_behind) {
        Status::Behind {
            tool,
            line,
            releases: behind,
            latest: newest.to_string(),
        }
    } else {
        Status::Supported {
            note: format!("{behind} behind stable {newest}"),
        }
    }
}

fn no_line(
    tool: Tool,
    version: Version,
    line: String,
    releases: &Releases,
    policy: Policy,
) -> Status {
    let newest = releases.newest().and_then(crate::Line::version);
    match (policy, newest) {
        (Policy::LatestStable { max_behind }, _) => {
            latest_stable(tool, version, line, releases, max_behind)
        }
        (Policy::LatestMajor, Some(n)) if n > version => Status::Behind {
            tool,
            line,
            releases: majors_behind(version, n),
            latest: n.to_string(),
        },
        _ => Status::Unknown {
            reason: format!("no release data for line {line}"),
        },
    }
}
