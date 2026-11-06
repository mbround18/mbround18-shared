//! Aggregated outcome of a [`HealthChecks`](crate::HealthChecks) run and its wire renderings.

use std::borrow::Cow;
use std::time::{Duration, SystemTime};

use serde_json::{Map, Value, json};

use crate::check::Status;

/// How a check affects readiness.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `Down` fails readiness (503).
    Hard,
    /// `Down` only degrades (200).
    Soft,
}

/// Body format of the readiness endpoint and of [`HealthChecks::format`](crate::HealthChecks::format).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum HealthFormat {
    /// `ok` or `{name}: {reason}`.
    #[default]
    Text,
    /// The JSON document described in `contracts/health-endpoints.md`.
    Json,
}

/// Aggregate status of a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overall {
    /// Every check is `Up`.
    Up,
    /// Some check is `Degraded`, or a soft check is `Down`.
    Degraded,
    /// A hard check is `Down`, timed out or panicked.
    Down,
}

impl Overall {
    /// Wire name: `up`, `degraded` or `down`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Degraded => "degraded",
            Self::Down => "down",
        }
    }
}

/// One check's outcome within a run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckResult {
    /// Registered name.
    pub name: Cow<'static, str>,
    /// Hard or soft.
    pub kind: Kind,
    /// What the check reported, or the synthetic `Down` for a timeout/panic.
    pub status: Status,
    /// Wall time the check took (capped at the timeout).
    pub duration: Duration,
}

/// Result of [`HealthChecks::run`](crate::HealthChecks::run).
#[derive(Clone, Debug)]
pub struct Report {
    /// Aggregate per FR-009.
    pub overall: Overall,
    /// Per-check results in registration order.
    pub checks: Vec<CheckResult>,
    /// When the run finished, from the registry's `now_fn`.
    pub timestamp: SystemTime,
}

impl Report {
    /// Aggregate `checks` into a report.
    #[must_use]
    pub fn new(checks: Vec<CheckResult>, timestamp: SystemTime) -> Self {
        let overall = checks.iter().fold(Overall::Up, |acc, c| {
            let this = match (&c.status, c.kind) {
                (Status::Up, _) => Overall::Up,
                (Status::Down(_), Kind::Hard) => Overall::Down,
                (Status::Degraded(_), _) | (Status::Down(_), Kind::Soft) => Overall::Degraded,
            };
            if this as u8 > acc as u8 { this } else { acc }
        });
        Self {
            overall,
            checks,
            timestamp,
        }
    }

    /// `503` when `overall` is `Down`, else `200`.
    #[must_use]
    pub const fn status_code(&self) -> u16 {
        match self.overall {
            Overall::Down => 503,
            Overall::Up | Overall::Degraded => 200,
        }
    }

    /// The first registered hard check that is `Down`, if any.
    #[must_use]
    pub fn first_hard_failure(&self) -> Option<&CheckResult> {
        self.checks
            .iter()
            .find(|c| c.kind == Kind::Hard && matches!(c.status, Status::Down(_)))
    }

    /// Text body: `ok`, or `{name}: {reason}` of the first failing hard check.
    #[must_use]
    pub fn text(&self) -> String {
        self.first_hard_failure().map_or_else(
            || String::from("ok"),
            |c| format!("{}: {}", c.name, c.status.reason().unwrap_or("down")),
        )
    }

    /// JSON body per `contracts/health-endpoints.md`.
    #[must_use]
    pub fn json(&self) -> Value {
        let mut checks = Map::with_capacity(self.checks.len());
        for c in &self.checks {
            let mut entry = Map::with_capacity(3);
            entry.insert("status".into(), Value::from(c.status.as_str()));
            if let Some(reason) = c.status.reason() {
                entry.insert("reason".into(), Value::from(reason));
            }
            let millis = u64::try_from(c.duration.as_millis()).unwrap_or(u64::MAX);
            entry.insert("durationMs".into(), Value::from(millis));
            checks.insert(c.name.to_string(), Value::Object(entry));
        }
        json!({
            "status": self.overall.as_str(),
            "checks": Value::Object(checks),
            "timestamp": humantime::format_rfc3339_millis(self.timestamp).to_string(),
        })
    }
}
