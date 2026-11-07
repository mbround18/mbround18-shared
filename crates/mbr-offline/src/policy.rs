use crate::{Attempt, Backoff, Expect, HoldReason, Override, OverrideOutcome, SendOutcome};

/// The longest delay [`Policy::retry_delay_ms`] returns: one hour.
pub const MAX_RETRY_DELAY_MS: u64 = 3_600_000;

/// The response policy: the default classification table (contracts/policy.md) plus
/// per-status overrides.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Policy {
    overrides: Vec<Override>,
    backoff: Backoff,
}

/// Builder for [`Policy`].
#[derive(Debug, Clone, Default)]
#[must_use]
pub struct PolicyBuilder {
    policy: Policy,
}

impl PolicyBuilder {
    /// Turn `status` into `outcome`, with `reason` copied into the result.
    pub fn override_status(
        mut self,
        status: u16,
        outcome: OverrideOutcome,
        reason: impl Into<String>,
    ) -> Self {
        self.policy.overrides.push(Override {
            status,
            outcome,
            reason: reason.into(),
        });
        self
    }

    /// The backoff used by [`Policy::retry_delay_ms`].
    pub const fn backoff(mut self, backoff: Backoff) -> Self {
        self.policy.backoff = backoff;
        self
    }

    /// Finish.
    #[must_use]
    pub fn build(self) -> Policy {
        self.policy
    }
}

fn is_json(content_type: Option<&str>) -> bool {
    let Some(ct) = content_type else { return false };
    let mime = ct
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    mime == "application/json" || (mime.starts_with("application/") && mime.ends_with("+json"))
}

fn network(reason: &str) -> SendOutcome {
    SendOutcome::Retry {
        after_ms: None,
        network: true,
        reason: reason.to_owned(),
    }
}

const fn hold(reason: HoldReason) -> SendOutcome {
    SendOutcome::Hold {
        reason,
        detail: None,
    }
}

impl Policy {
    /// A policy with these overrides and the default backoff.
    #[must_use]
    pub fn new(overrides: Vec<Override>) -> Self {
        Self {
            overrides,
            backoff: Backoff::default(),
        }
    }

    /// Start a builder.
    pub fn builder() -> PolicyBuilder {
        PolicyBuilder::default()
    }

    /// The overrides, in match order.
    #[must_use]
    pub fn overrides(&self) -> &[Override] {
        &self.overrides
    }

    /// Classify one attempt. First match wins; overrides are checked after the
    /// `allowed`/`stale_contract` holds and before everything else.
    #[must_use]
    pub fn classify(&self, a: &Attempt) -> SendOutcome {
        if !a.allowed {
            return hold(HoldReason::NotAllowed);
        }
        if a.stale_contract {
            return hold(HoldReason::StaleContract);
        }
        let after_ms = a
            .retry_after
            .as_deref()
            .and_then(|v| crate::parse_retry_after(v, a.now_ms).ok());
        if let Some(status) = a.status
            && let Some(o) = self.overrides.iter().find(|o| o.status == status)
        {
            return match o.outcome {
                OverrideOutcome::Retry => SendOutcome::Retry {
                    after_ms,
                    network: false,
                    reason: o.reason.clone(),
                },
                OverrideOutcome::Hold => SendOutcome::Hold {
                    reason: HoldReason::Policy,
                    detail: Some(o.reason.clone()),
                },
                OverrideOutcome::Rejected => SendOutcome::Rejected {
                    status,
                    code: a.problem_code.clone(),
                    reason: o.reason.clone(),
                },
            };
        }
        if a.timed_out {
            return network(if a.starved {
                "timeout-starved"
            } else {
                "timeout"
            });
        }
        let Some(status) = a.status else {
            return network("network");
        };
        let retry = |reason: String| SendOutcome::Retry {
            after_ms,
            network: false,
            reason,
        };
        match status {
            300..=399 => network("redirect"),
            200..=299
                if status != 204
                    && a.expect == Expect::Json
                    && !is_json(a.content_type.as_deref()) =>
            {
                network("captive-portal")
            }
            200..=299 => SendOutcome::Done,
            401 => hold(HoldReason::Unauthenticated),
            403 => hold(HoldReason::Forbidden),
            408 | 425 | 429 | 500..=599 => retry(status.to_string()),
            409 if matches!(
                a.problem_code.as_deref(),
                None | Some("idempotency-in-progress" | "locked")
            ) =>
            {
                retry("conflict-in-progress".to_owned())
            }
            400..=499 => SendOutcome::Rejected {
                status,
                code: a.problem_code.clone(),
                reason: a
                    .detail
                    .clone()
                    .or_else(|| a.problem_code.clone())
                    .unwrap_or_else(|| status.to_string()),
            },
            _ => network("unexpected-status"),
        }
    }

    /// How long to wait before the next try: the larger of `Retry-After` and the backoff for
    /// `failures` earlier failures, at most [`MAX_RETRY_DELAY_MS`]. `0` for anything but a retry.
    #[must_use]
    pub fn retry_delay_ms(&self, outcome: &SendOutcome, failures: u32, jitter: f64) -> u64 {
        match outcome {
            SendOutcome::Retry { after_ms, .. } => after_ms
                .unwrap_or(0)
                .max(self.backoff.delay_ms(failures, jitter))
                .min(MAX_RETRY_DELAY_MS),
            _ => 0,
        }
    }
}
