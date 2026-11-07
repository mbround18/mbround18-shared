//! [`idempotent_insert`] and [`Created`]: natural-key creates that report `again` (feature
//! `postgres`, FR-041).

use sqlx::postgres::PgRow;
use sqlx::{FromRow, Row as _};

use crate::error::IdempotencyError;

/// A row from an [`idempotent_insert`] statement: the row itself and whether it already
/// existed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Created<T> {
    /// The inserted (or existing) row.
    pub value: T,
    /// `true` when the natural key already existed and nothing new was inserted.
    pub again: bool,
}

impl<'r, T: FromRow<'r, PgRow>> FromRow<'r, PgRow> for Created<T> {
    fn from_row(row: &'r PgRow) -> Result<Self, sqlx::Error> {
        Ok(Self {
            value: T::from_row(row)?,
            again: row.try_get("again")?,
        })
    }
}

/// Whether `ident` matches `^[a-z_][a-z0-9_]{0,62}$`.
fn valid_ident(ident: &str) -> bool {
    let b = ident.as_bytes();
    !b.is_empty()
        && b.len() <= 63
        && (b[0].is_ascii_lowercase() || b[0] == b'_')
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_')
}

/// Build an `INSERT` that returns the existing row instead of failing when the natural key
/// `conflict` already exists, plus an `again` column:
///
/// ```text
/// INSERT INTO t (c1, …, cn) VALUES ($1, …, $n)
/// ON CONFLICT (k1, …) DO UPDATE SET k1 = EXCLUDED.k1
/// RETURNING *, (xmax <> 0) AS again
/// ```
///
/// Build it once (`LazyLock<String>`) and read rows as [`Created<T>`]. The no-op `DO UPDATE`
/// is what makes Postgres return the existing row (`DO NOTHING` returns none), and `xmax` is
/// non-zero exactly when that update path ran.
///
/// Caveat: `NULL`s in conflict columns are never equal, so such rows are never deduplicated.
/// Use `NOT NULL` columns or a `NULLS NOT DISTINCT` unique index (Postgres 15+).
///
/// ```
/// let sql = mbr_idempotency::idempotent_insert("leads", &["team", "raw"], &["team", "raw"]).unwrap();
/// assert!(sql.ends_with("RETURNING *, (xmax <> 0) AS again"));
/// ```
///
/// # Errors
/// [`IdempotencyError::InvalidInsert`] when an identifier does not match
/// `^[a-z_][a-z0-9_]{0,62}$`, `columns` is empty or repeats a name, or `conflict` is empty or
/// names a column not in `columns`.
pub fn idempotent_insert(
    table: &str,
    columns: &[&str],
    conflict: &[&str],
) -> Result<String, IdempotencyError> {
    let invalid = |msg: String| Err(IdempotencyError::InvalidInsert(msg));
    if let Some(bad) = std::iter::once(&table)
        .chain(columns)
        .chain(conflict)
        .find(|i| !valid_ident(i))
    {
        return invalid(format!("invalid identifier {bad:?}"));
    }
    if columns.is_empty() {
        return invalid("columns must not be empty".into());
    }
    if let Some((_, dup)) = columns
        .iter()
        .enumerate()
        .find(|(i, c)| columns[..*i].contains(c))
    {
        return invalid(format!("column {dup:?} is listed twice"));
    }
    let Some(first) = conflict.first() else {
        return invalid("conflict must not be empty".into());
    };
    if let Some(stray) = conflict.iter().find(|c| !columns.contains(c)) {
        return invalid(format!("conflict column {stray:?} is not in columns"));
    }
    let params = (1..=columns.len())
        .map(|n| format!("${n}"))
        .collect::<Vec<_>>()
        .join(", ");
    Ok(format!(
        "INSERT INTO {table} ({cols}) VALUES ({params}) ON CONFLICT ({keys}) \
         DO UPDATE SET {first} = EXCLUDED.{first} RETURNING *, (xmax <> 0) AS again",
        cols = columns.join(", "),
        keys = conflict.join(", "),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_contract_sql() {
        let sql = idempotent_insert(
            "leads",
            &["team", "event", "raw", "scanned_at"],
            &["team", "event", "raw"],
        )
        .unwrap_or_default();
        assert_eq!(
            sql,
            "INSERT INTO leads (team, event, raw, scanned_at) VALUES ($1, $2, $3, $4) \
             ON CONFLICT (team, event, raw) DO UPDATE SET team = EXCLUDED.team \
             RETURNING *, (xmax <> 0) AS again"
        );
    }

    #[test]
    fn rejects_bad_identifiers_and_lists() {
        let long = "a".repeat(64);
        let max = "a".repeat(63);
        assert!(idempotent_insert(&max, &["a"], &["a"]).is_ok());
        assert!(idempotent_insert("_t1", &["_c9"], &["_c9"]).is_ok());
        for (table, cols, conflict) in [
            ("Leads", &["a"][..], &["a"][..]),
            ("1leads", &["a"], &["a"]),
            ("leads;drop", &["a"], &["a"]),
            ("", &["a"], &["a"]),
            (long.as_str(), &["a"], &["a"]),
            ("leads", &["a b"], &["a b"]),
            ("leads", &["a"], &["\"a\""]),
            ("leads", &[], &["a"]),
            ("leads", &["a"], &[]),
            ("leads", &["a"], &["b"]),
            ("leads", &["a", "a"], &["a"]),
        ] {
            assert!(
                matches!(
                    idempotent_insert(table, cols, conflict),
                    Err(IdempotencyError::InvalidInsert(_))
                ),
                "{table:?} {cols:?} {conflict:?}"
            );
        }
    }
}
