//! The parsed formula. Internal: only results leave the crate.

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Expr {
    Number(f64),
    Placeholder(String),
    Dice(DiceTerm),
    /// `{a, b, ...}` with keep/drop modifiers that act on the items' totals.
    Pool(Vec<Self>, Vec<Modifier<Amount>>),
    Neg(Box<Self>),
    BinOp(Box<Self>, BinOp, Box<Self>),
    MathFn(MathFn, Box<Self>),
    /// A number or a placeholder with a label. A dice term holds its own.
    Labelled(Box<Self>, String),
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
    pub(crate) modifiers: Vec<Modifier<Amount>>,
    pub(crate) label: Option<String>,
}

/// A number in a modifier, as written.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Amount {
    Fixed(i64),
    /// An expression in parentheses. The parser lets no dice into it.
    Expr(Box<Expr>),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Sides {
    Numeric(Box<Expr>),
    /// -1, 0 or 1.
    Fate,
    /// 0 (tails) or 1 (heads).
    Coin,
    /// These faces, each as likely as the others.
    Faces(Vec<i64>),
}

/// A modifier. The parser makes them with an [`Amount`] for each number, and `fix_modifiers`
/// turns those into plain numbers when the term rolls. The number of dice to keep or drop, and a
/// `cap`, are never negative once fixed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Modifier<N = i64> {
    KeepHighest(N),
    KeepLowest(N),
    DropHighest(N),
    DropLowest(N),
    /// Replace the roll once.
    Reroll(Condition<N>),
    /// Replace the roll for as long as it matches.
    RerollRecursive(Condition<N>),
    /// Add another roll for as long as the last one matches, at most `cap` times.
    Explode {
        kind: ExplodeKind,
        cap: Option<N>,
        condition: Condition<N>,
    },
    /// Add one more roll at most.
    ExplodeOnce(Condition<N>),
    /// Take one more roll off the die if its first settled roll matches.
    Implode(Condition<N>),
    Min(N),
    Max(N),
    CountSuccesses(Condition<N>),
    /// Add one to the successes for each match.
    ExtraSuccess(Condition<N>),
    /// Take one from the successes for each match.
    CountFailures(Condition<N>),
    /// Take the value of each match from the successes.
    SubtractFailureValue(Condition<N>),
    Even,
    Odd,
    /// The sum of the kept dice, less this.
    MarginOfSuccess(N),
}

/// What an explosion does with the rolls it adds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExplodeKind {
    /// `x`: adds each of them.
    Plain,
    /// `xp`: adds each of them less 1.
    Penetrating,
    /// `xs`: adds each of them, and counting tests the sum.
    Compounding,
}

impl<N> Modifier<N> {
    pub(crate) const fn is_keep_drop(&self) -> bool {
        matches!(
            self,
            Self::KeepHighest(_) | Self::KeepLowest(_) | Self::DropHighest(_) | Self::DropLowest(_)
        )
    }

    /// Whether this makes the term a success count.
    pub(crate) const fn counts(&self) -> bool {
        matches!(
            self,
            Self::CountSuccesses(_)
                | Self::ExtraSuccess(_)
                | Self::CountFailures(_)
                | Self::SubtractFailureValue(_)
                | Self::Even
                | Self::Odd
                | Self::MarginOfSuccess(_)
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Condition<N = i64> {
    Eq(N),
    Gt(N),
    Gte(N),
    Lt(N),
    Lte(N),
    /// The die's highest face: what a bare `x` or `cs` means.
    MaxFace,
    /// The highest face or more: what a bare `cs` means for the sum of a compounding die.
    MaxFaceOrMore,
    /// The die's lowest face: what a bare `i` means.
    MinFace,
}

/// The lowest and highest face of a die.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FaceRange {
    pub(crate) lowest: i64,
    pub(crate) highest: i64,
}

impl Condition {
    pub(crate) const fn matches(self, value: i64, faces: FaceRange) -> bool {
        match self {
            Self::Eq(n) => value == n,
            Self::Gt(n) => value > n,
            Self::Gte(n) => value >= n,
            Self::Lt(n) => value < n,
            Self::Lte(n) => value <= n,
            Self::MaxFace => value == faces.highest,
            Self::MaxFaceOrMore => value >= faces.highest,
            Self::MinFace => value == faces.lowest,
        }
    }
}
