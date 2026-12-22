//! How to read a formula, and how large it may be.

use crate::eval::{MAX_ITERATIONS_PER_DIE, MAX_TOTAL_DICE};
use crate::parser::MAX_FORMULA_LEN;

/// How to read and roll a formula. The default is this crate's own notation and limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ParseOptions {
    /// What the notation means.
    pub dialect: Dialect,
    /// How large a formula and its roll may be.
    pub limits: Limits,
}

impl ParseOptions {
    /// The dialect and the limits of `thunderforge-dice`.
    pub const THUNDERFORGE: Self = Self {
        dialect: Dialect::ThunderForge,
        limits: Limits {
            max_len: 1_000,
            max_depth: 32,
            max_sides: 10_000,
            max_dice: 1_000,
            max_chain: 100,
        },
    };
}

/// What the notation means where engines disagree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Dialect {
    /// This crate's own.
    #[default]
    Standard,
    /// What `thunderforge-dice` gave the notation it had, with this crate's newer notation added.
    /// `docs/guides/dice.md` lists the differences.
    ThunderForge,
}

/// How large a formula and its roll may be. Going over a limit is an error.
///
/// The defaults are the crate's own limits. A higher number than the default has no effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The longest formula: in bytes, or in characters in the `ThunderForge` dialect.
    pub max_len: usize,
    /// How deep a formula may go, counting each operator of a chain such as `1+1+1` as a level.
    /// [`MAX_NESTING`](crate::MAX_NESTING) applies as well. No formula reaches the default.
    pub max_depth: usize,
    /// The most faces of a numeric die.
    pub max_sides: u32,
    /// The most dice in one roll, rerolls and explosions included.
    pub max_dice: u32,
    /// The most times one die may be rerolled or explode.
    pub max_chain: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_len: MAX_FORMULA_LEN,
            max_depth: MAX_FORMULA_LEN,
            max_sides: u32::MAX,
            max_dice: MAX_TOTAL_DICE,
            max_chain: MAX_ITERATIONS_PER_DIE,
        }
    }
}

impl Limits {
    /// These limits, none of them higher than the crate's own.
    pub(crate) fn capped(self) -> Self {
        let own = Self::default();
        Self {
            max_len: self.max_len.min(own.max_len),
            max_depth: self.max_depth.min(own.max_depth),
            max_sides: self.max_sides,
            max_dice: self.max_dice.min(own.max_dice),
            max_chain: self.max_chain.min(own.max_chain),
        }
    }
}
