//! The pure ack/nak/term/dead-letter decision table from `contracts/consumer-loop.md`.

use std::time::Duration;

use crate::backoff::Backoff;
use crate::delivery::Outcome;
use crate::error::HandlerError;

/// What the loop learned from running (or failing to run) the handler.
#[derive(Debug)]
pub enum HandlerResult {
    /// The handler returned.
    Returned(Result<Outcome, HandlerError>),
    /// The body did not decode as the expected event; `detail` is the decode error.
    Deserialize(String),
    /// The handler task panicked; `detail` is the panic message when it was a string.
    Panic(String),
}

/// What to do with the delivery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Acknowledge.
    Ack,
    /// Negative-acknowledge; redeliver after the delay.
    Nak(Duration),
    /// Terminate without a dead-letter copy (`dead_letter = false`).
    Term {
        /// Reason recorded on the term and in logs.
        error: &'static str,
    },
    /// Publish a dead-letter copy, then terminate.
    DeadLetter {
        /// `Mbr-Error` value.
        error: &'static str,
        /// `Mbr-Error-Detail` value (empty when there is none).
        detail: String,
    },
}

impl Decision {
    /// The `Mbr-Error` / term reason, if this decision has one.
    #[must_use]
    pub const fn error(&self) -> Option<&'static str> {
        match self {
            Self::Ack | Self::Nak(_) => None,
            Self::Term { error } | Self::DeadLetter { error, .. } => Some(error),
        }
    }
}

/// Inputs that do not vary per delivery.
#[derive(Debug, Clone, Copy)]
pub struct Policy<'a> {
    /// Deliveries after which a retry becomes a dead-letter.
    pub max_deliver: u32,
    /// Whether "dead-letter + term" or plain "term".
    pub dead_letter: bool,
    /// Delay table for retries without an explicit delay.
    pub backoff: &'a Backoff,
}

/// Decide what to do with a delivery on its `attempt`-th (1-based) delivery.
#[must_use]
pub fn decide(policy: Policy<'_>, attempt: u32, result: HandlerResult) -> Decision {
    let exhausted = attempt >= policy.max_deliver;
    let dead = |error: &'static str, detail: String| {
        if policy.dead_letter {
            Decision::DeadLetter { error, detail }
        } else {
            Decision::Term { error }
        }
    };
    let retry = |delay: Option<Duration>, detail: String| {
        if exhausted {
            dead("max_deliver", detail)
        } else {
            Decision::Nak(delay.unwrap_or_else(|| policy.backoff.delay(attempt)))
        }
    };
    match result {
        HandlerResult::Returned(Ok(Outcome::Ack)) => Decision::Ack,
        HandlerResult::Returned(Ok(Outcome::Retry(delay))) => retry(delay, String::new()),
        HandlerResult::Returned(Err(HandlerError::Retry(e))) => retry(None, e.to_string()),
        HandlerResult::Returned(Ok(Outcome::Term)) => dead("permanent", String::new()),
        HandlerResult::Returned(Err(HandlerError::Permanent(e))) => {
            dead("permanent", e.to_string())
        }
        HandlerResult::Deserialize(detail) => dead("deserialize", detail),
        HandlerResult::Panic(detail) => dead("panic", detail),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn backoff() -> Backoff {
        Backoff::new([
            Duration::from_secs(1),
            Duration::from_secs(5),
            Duration::from_secs(30),
        ])
        .unwrap()
    }

    fn policy(backoff: &Backoff, dead_letter: bool) -> Policy<'_> {
        Policy {
            max_deliver: 5,
            dead_letter,
            backoff,
        }
    }

    fn returned(r: Result<Outcome, HandlerError>) -> HandlerResult {
        HandlerResult::Returned(r)
    }

    #[test]
    fn ack_is_always_ack() {
        let b = backoff();
        for attempt in [1, 4, 5, 9] {
            for dl in [true, false] {
                assert_eq!(
                    decide(policy(&b, dl), attempt, returned(Ok(Outcome::Ack))),
                    Decision::Ack
                );
            }
        }
    }

    #[test]
    fn retry_below_max_naks_with_table_or_explicit_delay() {
        let b = backoff();
        let p = policy(&b, true);
        assert_eq!(
            decide(p, 1, returned(Ok(Outcome::Retry(None)))),
            Decision::Nak(Duration::from_secs(1))
        );
        assert_eq!(
            decide(p, 2, returned(Err(HandlerError::retry("db down")))),
            Decision::Nak(Duration::from_secs(5))
        );
        assert_eq!(
            decide(p, 4, returned(Ok(Outcome::Retry(None)))),
            Decision::Nak(Duration::from_secs(30)),
            "clamps to the last table entry"
        );
        assert_eq!(
            decide(
                p,
                1,
                returned(Ok(Outcome::Retry(Some(Duration::from_millis(7)))))
            ),
            Decision::Nak(Duration::from_millis(7))
        );
    }

    #[test]
    fn retry_at_or_past_max_dead_letters_max_deliver() {
        let b = backoff();
        for attempt in [5, 6] {
            assert_eq!(
                decide(
                    policy(&b, true),
                    attempt,
                    returned(Ok(Outcome::Retry(None)))
                ),
                Decision::DeadLetter {
                    error: "max_deliver",
                    detail: String::new()
                }
            );
            assert_eq!(
                decide(
                    policy(&b, true),
                    attempt,
                    returned(Ok(Outcome::Retry(Some(Duration::from_secs(1)))))
                ),
                Decision::DeadLetter {
                    error: "max_deliver",
                    detail: String::new()
                },
                "an explicit delay does not extend max_deliver"
            );
            assert_eq!(
                decide(
                    policy(&b, true),
                    attempt,
                    returned(Err(HandlerError::retry("still down")))
                ),
                Decision::DeadLetter {
                    error: "max_deliver",
                    detail: "still down".into()
                }
            );
            assert_eq!(
                decide(
                    policy(&b, false),
                    attempt,
                    returned(Ok(Outcome::Retry(None)))
                ),
                Decision::Term {
                    error: "max_deliver"
                }
            );
        }
    }

    #[test]
    fn permanent_dead_letters_at_any_attempt() {
        let b = backoff();
        for attempt in [1, 5, 6] {
            assert_eq!(
                decide(policy(&b, true), attempt, returned(Ok(Outcome::Term))),
                Decision::DeadLetter {
                    error: "permanent",
                    detail: String::new()
                }
            );
            assert_eq!(
                decide(
                    policy(&b, true),
                    attempt,
                    returned(Err(HandlerError::permanent("bad order")))
                ),
                Decision::DeadLetter {
                    error: "permanent",
                    detail: "bad order".into()
                }
            );
            assert_eq!(
                decide(policy(&b, false), attempt, returned(Ok(Outcome::Term))),
                Decision::Term { error: "permanent" }
            );
        }
    }

    #[test]
    fn deserialize_and_panic_dead_letter_with_detail() {
        let b = backoff();
        for attempt in [1, 5] {
            assert_eq!(
                decide(
                    policy(&b, true),
                    attempt,
                    HandlerResult::Deserialize("missing field".into())
                ),
                Decision::DeadLetter {
                    error: "deserialize",
                    detail: "missing field".into()
                }
            );
            assert_eq!(
                decide(
                    policy(&b, true),
                    attempt,
                    HandlerResult::Panic("boom".into())
                ),
                Decision::DeadLetter {
                    error: "panic",
                    detail: "boom".into()
                }
            );
            assert_eq!(
                decide(
                    policy(&b, false),
                    attempt,
                    HandlerResult::Panic("boom".into())
                ),
                Decision::Term { error: "panic" }
            );
            assert_eq!(
                decide(
                    policy(&b, false),
                    attempt,
                    HandlerResult::Deserialize("x".into())
                ),
                Decision::Term {
                    error: "deserialize"
                }
            );
        }
    }

    #[test]
    fn error_accessor() {
        assert_eq!(Decision::Ack.error(), None);
        assert_eq!(Decision::Nak(Duration::ZERO).error(), None);
        assert_eq!(Decision::Term { error: "panic" }.error(), Some("panic"));
        assert_eq!(
            Decision::DeadLetter {
                error: "permanent",
                detail: String::new()
            }
            .error(),
            Some("permanent")
        );
    }
}
