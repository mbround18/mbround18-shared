//! The parsed formula. Internal: only results leave the crate.

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Expr {
    Number(f64),
    Placeholder(String),
    Dice(DiceTerm),
    /// `{a, b, ...}` with keep/drop modifiers that act on the items' totals.
    Pool(Vec<Self>, Vec<Modifier>),
    Neg(Box<Self>),
    BinOp(Box<Self>, BinOp, Box<Self>),
    MathFn(MathFn, Box<Self>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MathFn {
    Floor,
    Ceil,
    Round,
    Abs,
}

/// `NdM` with its modifiers. The count and the size are expressions, so `(2d4)d8` and
/// `1d(1d20)` need nothing special.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DiceTerm {
    pub(crate) count: Box<Expr>,
    pub(crate) sides: Sides,
    pub(crate) modifiers: Vec<Modifier>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Sides {
    Numeric(Box<Expr>),
    /// -1, 0 or 1.
    Fate,
    /// 0 (tails) or 1 (heads).
    Coin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Modifier {
    KeepHighest(u32),
    KeepLowest(u32),
    DropHighest(u32),
    DropLowest(u32),
    /// Replace the roll once.
    Reroll(Condition),
    /// Replace the roll for as long as it matches.
    RerollRecursive(Condition),
    /// Add another roll for as long as the last one matches, at most `cap` times.
    Explode {
        cap: Option<u32>,
        condition: Condition,
    },
    /// Add one more roll at most.
    ExplodeOnce(Condition),
    Min(i64),
    Max(i64),
    CountSuccesses(Condition),
    /// Take one from the successes for each match.
    CountFailures(Condition),
    /// Take the value of each match from the successes.
    SubtractFailureValue(Condition),
    Even,
    Odd,
    /// The sum of the kept dice, less this.
    MarginOfSuccess(i64),
}

impl Modifier {
    pub(crate) const fn is_keep_drop(self) -> bool {
        matches!(
            self,
            Self::KeepHighest(_) | Self::KeepLowest(_) | Self::DropHighest(_) | Self::DropLowest(_)
        )
    }

    /// Whether this makes the term a success count.
    pub(crate) const fn counts(self) -> bool {
        matches!(
            self,
            Self::CountSuccesses(_)
                | Self::CountFailures(_)
                | Self::SubtractFailureValue(_)
                | Self::Even
                | Self::Odd
                | Self::MarginOfSuccess(_)
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Condition {
    Eq(i64),
    Gt(i64),
    Gte(i64),
    Lt(i64),
    Lte(i64),
    /// The die's highest face: what a bare `x` or `cs` means.
    MaxFace,
}

impl Condition {
    pub(crate) const fn matches(self, value: i64, max_face: i64) -> bool {
        match self {
            Self::Eq(n) => value == n,
            Self::Gt(n) => value > n,
            Self::Gte(n) => value >= n,
            Self::Lt(n) => value < n,
            Self::Lte(n) => value <= n,
            Self::MaxFace => value == max_face,
        }
    }
}
