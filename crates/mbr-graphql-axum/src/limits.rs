//! Query depth and complexity limits.

use std::num::NonZeroUsize;

use mbr_config::{Lookup, ProcessEnv, Resolver};

use crate::{GraphqlError, Result};

/// Depth and complexity budgets applied to every operation. There is no "unlimited": raise
/// the number instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraphqlLimits {
    /// Maximum selection depth (`GRAPHQL_MAX_DEPTH`, default 12).
    pub max_depth: NonZeroUsize,
    /// Maximum complexity (`GRAPHQL_MAX_COMPLEXITY`, default 1000).
    pub max_complexity: NonZeroUsize,
}

impl Default for GraphqlLimits {
    fn default() -> Self {
        Self {
            max_depth: NonZeroUsize::new(12).unwrap_or(NonZeroUsize::MIN),
            max_complexity: NonZeroUsize::new(1000).unwrap_or(NonZeroUsize::MIN),
        }
    }
}

impl GraphqlLimits {
    /// Read `GRAPHQL_MAX_DEPTH` / `GRAPHQL_MAX_COMPLEXITY` from the process environment.
    ///
    /// # Errors
    /// [`GraphqlError::Config`] when a variable is `0`, negative or not a number.
    pub fn from_env() -> Result<Self> {
        Self::from_lookup(&ProcessEnv)
    }

    /// As [`from_env`](Self::from_env), through `lookup`.
    ///
    /// # Errors
    /// As [`from_env`](Self::from_env).
    pub fn from_lookup<L: Lookup + ?Sized>(lookup: &L) -> Result<Self> {
        let r = Resolver::from_lookup(lookup);
        let d = Self::default();
        Ok(Self {
            max_depth: read(&r, "GRAPHQL_MAX_DEPTH")?.unwrap_or(d.max_depth),
            max_complexity: read(&r, "GRAPHQL_MAX_COMPLEXITY")?.unwrap_or(d.max_complexity),
        })
    }
}

fn read<L: Lookup>(r: &Resolver<L>, var: &'static str) -> Result<Option<NonZeroUsize>> {
    r.parse_opt::<NonZeroUsize>(var)
        .map_err(|_| GraphqlError::Config {
            var,
            reason: "expected a whole number of at least 1".to_owned(),
        })
}
