//! Sign-up bot check: proof-of-work challenges kept server-side, single use,
//! with expiry.
//!
//! A [`BotCheck`] hands out a [`Challenge`] and judges the answer. Callers
//! never see which driver is behind the trait, so a hosted check could
//! replace the proof of work as its own crate without touching business code.
//!
//! Two drivers, chosen at runtime by [`botcheck_from_env`]:
//!
//! - [`Pow`]: the browser finds a decimal `nonce` such that
//!   `SHA-256(salt ‖ nonce)` starts with `bits` zero bits. Cheap for one
//!   person, expensive for a script making thousands of accounts. No third
//!   party, no cookie, nothing to click.
//! - [`Off`]: every answer passes. For local development and tests.
//!
//! [`ChallengeLedger`] stores issued challenges in memory, so each one can be
//! used once and expires (default five minutes, measured with an injected
//! [`Clock`]). Every `verify` runs in a `botcheck.verify` span carrying the
//! provider and the verdict, never the answer.
//!
//! No I/O beyond the OS random source.
//!
//! ```
//! use mbr_botcheck::{ChallengeLedger, Verdict, botcheck_from_env, verify};
//!
//! # fn main() -> Result<(), mbr_botcheck::BotCheckError> {
//! // BOT_CHECK_PROVIDER=pow (default), BOT_CHECK_BITS=18 (default).
//! let ledger = ChallengeLedger::new(botcheck_from_env()?);
//!
//! // GET /signup: send the id, salt and difficulty to the browser.
//! if let Some((id, challenge)) = ledger.issue() {
//!     let (id_hex, salt_hex, bits) = (id.to_string(), challenge.salt_hex(), challenge.bits);
//!     # let _ = (&id_hex, &salt_hex, bits);
//!     // The browser solves it (see the README for a TypeScript solver).
//!     # let nonce = (0..=u64::MAX).map(|n| n.to_string())
//!     #     .find(|n| verify(&challenge.salt, challenge.bits, n)).unwrap_or_default();
//!
//!     // POST /signup: the browser sends back the id and its nonce.
//!     let id = id_hex.parse().ok();
//!     match ledger.verify(id.as_ref(), Some(&nonce)) {
//!         Verdict::Passed => { /* create the account */ }
//!         Verdict::Missing | Verdict::Failed | Verdict::Expired => { /* refuse */ }
//!     }
//! }
//! # Ok(())
//! # }
//! ```
#![forbid(unsafe_code)]

mod ledger;
mod pow;
mod select;

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
#[doc = include_str!("../llms.md")]
struct ReadmeDoctests;

pub use ledger::{ChallengeId, ChallengeIdError, ChallengeLedger, DEFAULT_CAPACITY, DEFAULT_TTL};
pub use mbr_testkit::{Clock, SystemClock};
pub use pow::{MAX_BITS, MAX_NONCE_LEN, MIN_BITS, Off, Pow, SALT_BYTES, verify};
pub use select::{BotCheckError, DEFAULT_BITS, botcheck_from_env, botcheck_from_lookup};

/// What the browser must solve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Challenge {
    /// Random bytes the nonce is hashed after.
    pub salt: [u8; SALT_BYTES],
    /// How many leading zero bits the hash must have.
    pub bits: u8,
}

impl Challenge {
    /// The salt as 32 lowercase hex characters, for sending to the browser.
    #[must_use]
    pub fn salt_hex(&self) -> String {
        hex::encode(self.salt)
    }
}

/// The judgement on an answer.
///
/// `Missing` and `Failed` are separate so the counts tell a broken browser
/// from a script. `Expired` comes only from [`ChallengeLedger`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Verdict {
    /// The answer solves the challenge.
    Passed,
    /// No answer was sent.
    Missing,
    /// The answer is wrong, malformed, or for no live challenge.
    Failed,
    /// The challenge was found but is older than the ledger's TTL.
    Expired,
}

impl Verdict {
    /// A stable lowercase label for logs and metrics.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Missing => "missing",
            Self::Failed => "failed",
            Self::Expired => "expired",
        }
    }

    /// Whether this is [`Verdict::Passed`].
    #[must_use]
    pub const fn is_passed(self) -> bool {
        matches!(self, Self::Passed)
    }
}

/// A bot-check driver: issues challenges and judges answers.
pub trait BotCheck: Send + Sync {
    /// A new challenge, or `None` when this driver needs none.
    fn challenge(&self) -> Option<Challenge>;
    /// Judge `answer` against the challenge the caller stored for it.
    /// `challenge` is `None` when the caller found no live one.
    fn check(&self, challenge: Option<&Challenge>, answer: Option<&str>) -> Verdict;
    /// A short name for logs and the startup line.
    fn name(&self) -> &'static str;
}
