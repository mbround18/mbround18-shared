//! Introspection and `GraphiQL` switches: builder > env > default.

use mbr_config::{Lookup, Resolver};

use crate::{GraphqlError, Result};

/// `explicit` if set, else `var` from `lookup` (`true`/`1`/`false`/`0`, any case), else
/// `default`.
pub(crate) fn resolve(
    explicit: Option<bool>,
    lookup: &dyn Lookup,
    var: &'static str,
    default: bool,
) -> Result<bool> {
    if let Some(v) = explicit {
        return Ok(v);
    }
    let raw = Resolver::from_lookup(lookup)
        .string_opt(var)
        .map_err(|e| GraphqlError::Config {
            var,
            reason: e.to_string(),
        })?;
    match raw.as_deref().map(str::to_ascii_lowercase).as_deref() {
        None => Ok(default),
        Some("true" | "1") => Ok(true),
        Some("false" | "0") => Ok(false),
        Some(_) => Err(GraphqlError::Config {
            var,
            reason: "expected true, false, 1 or 0".to_owned(),
        }),
    }
}
