//! Errors. Messages name the table or channel, never a row.

/// What went wrong.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// A table, column or channel name is not a plain lower-case identifier.
    #[error("{0:?} is not a valid identifier ([a-z_][a-z0-9_]{{0,62}}, optionally schema.name)")]
    Identifier(String),
    /// The listener could not connect.
    #[error("listener connect failed: {0}")]
    Connect(#[source] sqlx::Error),
    /// `LISTEN` on a channel failed.
    #[error("LISTEN {channel} failed: {reason}")]
    Listen {
        /// The channel.
        channel: String,
        /// Why.
        reason: String,
    },
    /// A query failed.
    #[error("query failed: {0}")]
    Query(#[source] sqlx::Error),
}

/// `Result` with this crate's [`Error`].
pub type Result<T> = std::result::Result<T, Error>;

/// Check one identifier part and return it double-quoted.
fn part(raw: &str, whole: &str) -> Result<String> {
    let mut bytes = raw.bytes();
    let first_ok = bytes
        .next()
        .is_some_and(|b| b.is_ascii_lowercase() || b == b'_');
    let rest_ok = bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    if first_ok && rest_ok && raw.len() <= 63 {
        Ok(format!("\"{raw}\""))
    } else {
        Err(Error::Identifier(whole.to_owned()))
    }
}

/// A table or column name, optionally `schema.name`, quoted for SQL.
pub(crate) fn qualified(raw: &str) -> Result<String> {
    match raw.split_once('.') {
        Some((schema, name)) => Ok(format!("{}.{}", part(schema, raw)?, part(name, raw)?)),
        None => part(raw, raw),
    }
}

/// A channel name: one plain identifier, at most `max` bytes. Returned unquoted.
pub(crate) fn channel(raw: &str, max: usize) -> Result<&str> {
    if raw.len() <= max && !raw.contains('.') {
        part(raw, raw)?;
        Ok(raw)
    } else {
        Err(Error::Identifier(raw.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_are_validated_and_quoted() {
        assert_eq!(qualified("world_events").unwrap(), "\"world_events\"");
        assert_eq!(
            qualified("app.world_events").unwrap(),
            "\"app\".\"world_events\""
        );
        for bad in [
            "",
            "World",
            "1abc",
            "a-b",
            "a b",
            "x\"; DROP TABLE t; --",
            "a.b.c",
            ".a",
            &"a".repeat(64),
        ] {
            assert!(qualified(bad).is_err(), "{bad:?}");
        }
        assert_eq!(channel("world_events", 63).unwrap(), "world_events");
        assert!(channel("a.b", 63).is_err());
        assert!(channel(&"a".repeat(48), 47).is_err());
    }
}
