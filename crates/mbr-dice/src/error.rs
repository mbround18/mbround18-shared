//! Every way a formula can fail to parse or roll.

/// Why a formula was refused. Nothing is ever guessed, defaulted or truncated instead.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub enum FormulaError {
    /// The text isn't a formula, or part of it can't be rolled.
    #[error("formula parse error at position {position}: {message}")]
    ParseError {
        /// What was wrong.
        message: String,
        /// The byte offset in the formula; 0 when it was only found while rolling.
        position: usize,
    },
    /// Part of the formula divides by zero.
    #[error("division by zero")]
    DivisionByZero,
    /// A binding, or a step of the arithmetic, is infinite or not a number.
    #[error("result is not a finite number")]
    NonFiniteResult,
    /// The formula names a placeholder that has no binding.
    #[error("missing value for placeholder \"{0}\"")]
    MissingPlaceholder(String),
    /// The roll needs more than [`MAX_TOTAL_DICE`](crate::MAX_TOTAL_DICE) dice.
    #[error("formula would roll more dice than the allowed bound")]
    DiceCountExceeded,
    /// One die needs more than [`MAX_ITERATIONS_PER_DIE`](crate::MAX_ITERATIONS_PER_DIE)
    /// extra rolls.
    #[error("a die's reroll/explosion chain exceeded the allowed bound")]
    IterationCapExceeded,
    /// A replay's recorded dice don't fit the formula they are replayed through.
    #[error("the recorded dice do not fit the formula: {0}")]
    ReplayMismatch(String),
}
