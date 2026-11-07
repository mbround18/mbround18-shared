use serde::{Deserialize, Serialize};

/// What the caller expects in a successful response body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Expect {
    /// A JSON body (`application/json` or `application/*+json`); anything else on a 2xx is
    /// treated as a captive portal. A 204 is always accepted.
    Json,
    /// No body.
    None,
    /// Any 2xx is success.
    #[default]
    Any,
}

/// One HTTP attempt, as a sender saw it. Fields at their defaults may be omitted in JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(default, rename_all = "camelCase")]
// A wire record, not a state machine: each flag is an independent fact about the attempt.
#[allow(clippy::struct_excessive_bools)]
pub struct Attempt {
    /// Response status; `None` for a network error or an aborted request.
    pub status: Option<u16>,
    /// The request was aborted by its timeout.
    pub timed_out: bool,
    /// Throughput was below the floor when it timed out (changes only the reason).
    pub starved: bool,
    /// The `Content-Type` response header.
    pub content_type: Option<String>,
    /// What a successful body should look like.
    pub expect: Expect,
    /// The `Retry-After` response header, verbatim.
    pub retry_after: Option<String>,
    /// `code` from an `application/problem+json` body.
    pub problem_code: Option<String>,
    /// `detail` (or `title`) from a problem body: shown to people when the item is rejected.
    pub detail: Option<String>,
    /// Wall clock at the response, in Unix milliseconds (resolves `Retry-After` dates).
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub now_ms: i64,
    /// The app allows sending now (signed in, consented, ...). `false` holds the item.
    pub allowed: bool,
    /// The item was built against an older contract than the server's.
    pub stale_contract: bool,
}

impl Default for Attempt {
    fn default() -> Self {
        Self {
            status: None,
            timed_out: false,
            starved: false,
            content_type: None,
            expect: Expect::Any,
            retry_after: None,
            problem_code: None,
            detail: None,
            now_ms: 0,
            allowed: true,
            stale_contract: false,
        }
    }
}

/// Why an item is held until something outside the queue changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum HoldReason {
    /// 401: sign in again.
    Unauthenticated,
    /// 403: the account lost access.
    Forbidden,
    /// The app said sending is not allowed now.
    NotAllowed,
    /// The client contract is older than the server's: reload.
    StaleContract,
    /// An [`Override`] chose to hold; its reason is in `detail`.
    Policy,
}

/// The result of classifying one attempt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[non_exhaustive]
pub enum SendOutcome {
    /// Delivered; drop the item.
    Done,
    /// Try again later.
    Retry {
        /// The server's `Retry-After`, in ms from now.
        after_ms: Option<u64>,
        /// Network-class failure: does not use up the item's tries.
        network: bool,
        /// Short machine-readable reason (`"network"`, `"503"`, `"captive-portal"`, ...).
        reason: String,
    },
    /// Keep the item but stop sending it until [`HoldReason`] is resolved.
    Hold {
        /// Why.
        reason: HoldReason,
        /// Extra text from an [`Override`].
        detail: Option<String>,
    },
    /// The server refused the item; keep it for the person to see and dismiss.
    Rejected {
        /// Response status.
        status: u16,
        /// Problem `code`, if the body had one.
        code: Option<String>,
        /// Text to show: problem detail, else code, else the status.
        reason: String,
    },
}

/// What an [`Override`] turns a status into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum OverrideOutcome {
    /// [`SendOutcome::Retry`] (not network-class; honours `Retry-After`).
    Retry,
    /// [`SendOutcome::Hold`] with [`HoldReason::Policy`].
    Hold,
    /// [`SendOutcome::Rejected`].
    Rejected,
}

/// A per-queue rule for one status, checked before the default table (FR-010).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Override {
    /// The response status it matches.
    pub status: u16,
    /// What that status becomes.
    pub outcome: OverrideOutcome,
    /// Copied into the outcome's reason (or `detail` for a hold).
    pub reason: String,
}
